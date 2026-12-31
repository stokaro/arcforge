//! The 7-Zip 26.06 reference writer produced these archives. The CLI has no
//! access to the writer while running the test.

use super::*;

const SEVENZ_CORPUS: &str = include_str!("../../../../tests/fixtures/sevenz-corpus.txt");

#[test]
fn reference_archives_list_preview_test_and_extract_completely_in_process() {
    for (name, hex) in [
        (
            "solid-lzma2",
            include_str!("../../../../tests/fixtures/7zip-26.06-solid.hex"),
        ),
        (
            "independent-lzma",
            include_str!("../../../../tests/fixtures/7zip-26.06-independent.hex"),
        ),
        (
            "stored",
            include_str!("../../../../tests/fixtures/7zip-26.06-stored.hex"),
        ),
    ] {
        let fixture = Fixture::new();
        let path = fixture.0.join(format!("{name}.7z"));
        let original = fixture_bytes(hex);
        fs::write(&path, &original).unwrap();

        let listing = success(cli("list", &path, &["--json", "--container"]));
        assert_eq!(listing["data"]["scope"]["format"], "7z");
        let guide = listing["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["path"] == "Docs/Guide.txt")
            .unwrap();
        let id = guide["id"]["id"].as_u64().unwrap().to_string();
        let preview = success(cli("preview", &path, &["--json", "--entry", &id]));
        assert_eq!(
            preview["data"]["preview"]["text"],
            "ArcForge 7z reference fixture\n"
        );
        assert_eq!(preview["data"]["preview"]["crc32_verified"], true);

        let checked = success(cli("test", &path, &["--json"]));
        assert_eq!(checked["data"]["report"]["outcome"], "verified");
        let selected = fixture.0.join("selected");
        success(extract(&path, &selected, &["--entry", &id]));
        assert_eq!(
            fs::read(selected.join("Docs/Guide.txt")).unwrap(),
            b"ArcForge 7z reference fixture\n"
        );
        assert!(!selected.join("README.txt").exists());

        let all = fixture.0.join("all");
        success(extract(&path, &all, &[]));
        assert_eq!(
            fs::read(all.join("README.txt")).unwrap(),
            b"archive members stay separate\n"
        );
        assert_eq!(fs::metadata(all.join("Blank.txt")).unwrap().len(), 0);
        assert!(all.join("Empty").is_dir());
        assert_eq!(fs::read(path).unwrap(), original);
    }
}

#[test]
fn corrupt_member_fails_test_and_leaves_independent_member_verifiable() {
    let fixture = Fixture::new();
    let path = fixture.0.join("damaged.7z");
    let mut bytes = fixture_bytes(include_str!(
        "../../../../tests/fixtures/7zip-26.06-stored.hex"
    ));
    let guide = b"ArcForge 7z reference fixture\n";
    let offset = bytes
        .windows(guide.len())
        .position(|window| window == guide)
        .unwrap();
    bytes[offset] ^= 1;
    fs::write(&path, &bytes).unwrap();
    let output = cli("test", &path, &["--json"]);
    assert_eq!(output.status.code(), Some(10));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let entries = report["data"]["report"]["entries"].as_array().unwrap();
    assert_eq!(report["data"]["report"]["outcome"], "damaged");
    assert_eq!(entries[3]["result"], "damaged");
    assert_eq!(entries[4]["result"], "verified");

    // An extraction leaves the damaged file out.
    let out = fixture.0.join("out");
    let output = cli(
        "extract",
        &path,
        &["--output", out.to_str().unwrap(), "--json"],
    );
    assert_eq!(output.status.code(), Some(11), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let report = &report["data"]["report"];
    let skipped = report["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "{report}");
    assert_eq!(skipped[0]["entry_id"], 3, "{report}");
    assert_eq!(skipped[0]["reason"], "damaged", "{report}");
    assert_eq!(report["error"], Value::Null, "{report}");
    assert!(!out.join(skipped[0]["path"].as_str().unwrap()).exists());
    let good = entries[4]["name"].as_str().unwrap();
    assert!(out.join(good).is_file(), "{good}");
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn a_link_is_listed_with_its_target_and_created() {
    let fixture = Fixture::new();
    let path = fixture.0.join("with-link.7z");
    let original = fixture_bytes(include_str!(
        "../../../../tests/fixtures/7zip-26.06-links.hex"
    ));
    fs::write(&path, &original).unwrap();
    let listing = success(cli("list", &path, &["--json", "--container"]));
    assert_eq!(listing["data"]["entries"][0]["path"], "alias.txt");
    assert_eq!(listing["data"]["entries"][0]["kind"], "symlink");
    let listing = success(cli("list", &path, &["--json"]));
    assert_eq!(
        listing["data"]["entries"][0]["link"]["target"],
        "regular.txt"
    );
    let output_path = fixture.0.join("out");
    // Windows creates links only in its developer mode.
    if cfg!(unix) {
        success(extract(&path, &output_path, &[]));
        let target = fs::read_link(output_path.join("alias.txt")).unwrap();
        assert_eq!(target, Path::new("regular.txt"));
    }
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn packed_lzma2_reads_without_a_tool_on_path() {
    let fixture = Fixture::new();
    let path = fixture.0.join("standalone.7z");
    fs::write(
        &path,
        fixture_bytes(include_str!(
            "../../../../tests/fixtures/7zip-26.06-solid.hex"
        )),
    )
    .unwrap();
    let result = success(
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["preview", "--entry", "4", "--json", "--"])
            .arg(&path)
            .current_dir(&fixture.0)
            .env("PATH", "")
            .output()
            .unwrap(),
    );
    assert_eq!(
        result["data"]["preview"]["text"],
        "archive members stay separate\n"
    );
}

#[test]
fn reference_solid_filters_decode_both_members_without_an_external_program() {
    let delta: Vec<_> = (32_u8..127).collect();
    for (name, hex, pattern) in [
        (
            "bcj-x86",
            include_str!("../../../../tests/fixtures/7zip-26.06-bcj-x86.hex"),
            &[0xe8, 1, 0, 0, 0, 0x90][..],
        ),
        (
            "bcj-arm64",
            include_str!("../../../../tests/fixtures/7zip-26.06-bcj-arm64.hex"),
            &[1, 0, 0, 0x94][..],
        ),
        (
            "delta4",
            include_str!("../../../../tests/fixtures/7zip-26.06-delta4.hex"),
            delta.as_slice(),
        ),
    ] {
        let fixture = Fixture::new();
        let original = fixture_bytes(hex);
        let path = fixture.0.join(format!("{name}.7z"));
        let destination = fixture.0.join("extracted");
        fs::write(&path, &original).unwrap();
        let checked = success(
            Command::new(env!("CARGO_BIN_EXE_afc"))
                .args(["test", "--json", "--"])
                .arg(&path)
                .current_dir(&fixture.0)
                .env("PATH", "")
                .output()
                .unwrap(),
        );
        assert_eq!(checked["data"]["report"]["outcome"], "verified", "{name}");
        assert_eq!(checked["data"]["report"]["verified"], 2, "{name}");
        let second = success(cli("list", &path, &["--json", "--container"]))["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["path"] == "02.dat")
            .unwrap()["id"]["id"]
            .as_u64()
            .unwrap()
            .to_string();

        success(extract(&path, &destination, &[]));
        for (member, len) in [("01.dat", 4093), ("02.dat", 5009)] {
            let expected: Vec<_> = pattern.iter().copied().cycle().take(len).collect();
            assert_eq!(
                fs::read(destination.join(member)).unwrap(),
                expected,
                "{name}"
            );
        }
        let selected = fixture.0.join("selected");
        success(extract(&path, &selected, &["--entry", &second]));
        assert!(!selected.join("01.dat").exists(), "{name}");
        assert_eq!(
            fs::read(selected.join("02.dat")).unwrap(),
            pattern
                .iter()
                .copied()
                .cycle()
                .take(5009)
                .collect::<Vec<_>>(),
            "{name}"
        );
        assert_eq!(fs::read(path).unwrap(), original);
    }
}

#[test]
fn a_7z_of_programs_at_the_highest_level_extracts() {
    let fixture = Fixture::new();
    let path = super::everyday::from_corpus(&fixture, SEVENZ_CORPUS, "bcj2.7z");
    let destination = fixture.0.join("out");
    let report = success(extract(&path, &destination, &[]));
    assert_eq!(report["data"]["report"]["files_written"], 2, "{report}");
    for name in ["program.bin", "text.txt"] {
        let source = super::everyday::from_corpus(&fixture, SEVENZ_CORPUS, name);
        assert!(fs::read(destination.join(name)).unwrap() == fs::read(source).unwrap());
    }
}

#[test]
fn files_with_a_7z_method_that_is_not_read_are_listed_and_left_out_of_an_extraction() {
    let fixture = Fixture::new();
    let path = super::everyday::from_corpus(&fixture, SEVENZ_CORPUS, "lz4.7z");
    let original = fs::read(&path).unwrap();
    let listing = success(cli("list", &path, &["--json"]));
    assert_eq!(listing["data"]["entries"].as_array().unwrap().len(), 2);

    // The dry run says the same, and writes nothing (#1070).
    let destination = fixture.0.join("out");
    let planned = success(extract(&path, &destination, &["--dry-run"]));
    assert!(!destination.exists());
    let done = extract(&path, &destination, &[]);
    assert_eq!(done.status.code(), Some(11), "{done:?}");
    let done: serde_json::Value = serde_json::from_slice(&done.stdout).unwrap();
    let report = &done["data"]["report"];
    let plan = &planned["data"];
    for (skipped, warnings) in [
        (&plan["items"], &plan["warnings"]),
        (&report["skipped"], &report["warnings"]),
    ] {
        let skipped = skipped.as_array().unwrap();
        assert_eq!(skipped.len(), 2, "{skipped:?}");
        assert!(skipped.iter().all(|item| item["reason"] == "not_read"));
        assert!(warnings.to_string().contains("LZ4"), "{warnings}");
    }
    assert_eq!(report["files_written"], 0, "{report}");
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn cli_creates_and_reopens_a_7z_without_an_external_program() {
    for level in ["0", "5", "9"] {
        let fixture = Fixture::new();
        let docs = fixture.0.join("Документы");
        fs::create_dir(&docs).unwrap();
        let data = b"ArcForge standalone 7z\n".repeat(4096);
        fs::write(docs.join("Guide.txt"), &data).unwrap();
        fs::write(docs.join("Blank.txt"), []).unwrap();
        fs::create_dir(docs.join("Empty")).unwrap();

        let path = fixture.0.join("created.7z");
        let create = || {
            Command::new(env!("CARGO_BIN_EXE_afc"))
                .args(["create", "--format", "7z", "--level", level, "--json"])
                .arg("--")
                .arg(&path)
                .arg(&docs)
                .env("PATH", "")
                .output()
                .unwrap()
        };
        let report = success(create());
        assert_eq!(report["data"]["report"]["format"], "7z");
        assert_eq!(report["data"]["report"]["files"], 2);
        assert_eq!(report["data"]["report"]["folders"], 2);
        let checked = success(cli("test", &path, &["--json"]));
        assert_eq!(checked["data"]["report"]["outcome"], "verified");

        let output = fixture.0.join("out");
        success(extract(&path, &output, &[]));
        let extracted = output.join("Документы");
        assert_eq!(fs::read(extracted.join("Guide.txt")).unwrap(), data);
        assert_eq!(fs::metadata(extracted.join("Blank.txt")).unwrap().len(), 0);
        assert!(extracted.join("Empty").is_dir());

        let original = fs::read(&path).unwrap();
        assert!(!create().status.success());
        assert_eq!(fs::read(&path).unwrap(), original);
    }
}

#[test]
fn written_lzma2_supports_matches_past_the_previous_dictionary_power_of_two() {
    let fixture = Fixture::new();
    let source = fixture.0.join("long-match.bin");
    let mut random = 0x931a_d951_u32;
    let mut data: Vec<u8> = (0..10_000)
        .map(|_| {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            random as u8
        })
        .collect();
    data.extend_from_within(..1000);
    fs::write(&source, &data).unwrap();
    let path = fixture.0.join("dictionary.7z");
    success(
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["create", "--format", "7z", "--level", "9", "--json"])
            .arg("--")
            .arg(&path)
            .arg(&source)
            .output()
            .unwrap(),
    );
    let out = fixture.0.join("out");
    success(extract(&path, &out, &[]));
    assert_eq!(
        fs::read(out.join(source.file_name().unwrap())).unwrap(),
        data
    );
}

#[test]
fn sevenz_creation_does_not_publish_when_verification_exceeds_its_read_budget() {
    let fixture = Fixture::new();
    let source = fixture.0.join("input.txt");
    fs::write(&source, b"source data").unwrap();
    let path = fixture.0.join("budget.7z");
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args([
            "create",
            "--format",
            "7z",
            "--max-read-bytes",
            "32",
            "--json",
        ])
        .arg("--")
        .arg(&path)
        .arg(&source)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!path.exists());
    assert_eq!(fs::read(&source).unwrap(), b"source data");
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 2);
}

/// Run `create` with `args` over `sources`, with no display.
fn create_from(archive: &Path, sources: &[&Path], args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("create")
        .args(args)
        .arg("--")
        .arg(archive)
        .args(sources)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("run create without a display")
}

/// `--open-as 7z` names a 7z by its format and its family, and a 7z
/// stored in a TAR opens with `--inner`, from a private copy of that one
/// entry, with or without naming the interpretation.
#[test]
fn a_7z_opens_by_its_format_and_inside_a_tar() {
    let fixture = Fixture::new();
    let docs = fixture.0.join("Docs");
    fs::create_dir(&docs).unwrap();
    fs::write(docs.join("Guide.txt"), b"ArcForge nested 7z\n").unwrap();
    let archive = fixture.0.join("inner.7z");
    success(create_from(
        &archive,
        &[&docs],
        &["--json", "--format", "7z"],
    ));
    for choice in ["7z", "7Z", "7z@0", "sevenz-rust2"] {
        let info = success(cli("info", &archive, &["--json", "--open-as", choice]));
        assert_eq!(info["data"]["capabilities"]["id"], "7z", "{choice}");
    }

    let outer = fixture.0.join("outer.tar");
    success(create_from(
        &outer,
        &[&archive],
        &["--json", "--format", "tar"],
    ));
    let listed = success(cli("list", &outer, &["--json"]));
    let inner = listed["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"]["display"] == "inner.7z")
        .expect("the 7z is listed")["id"]
        .to_string();
    for choice in [inner.clone(), format!("{inner}=7z")] {
        let nested = success(cli("list", &outer, &["--json", "--inner", &choice]));
        let names: Vec<_> = nested["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["name"]["display"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"Docs/Guide.txt"), "{choice}: {names:?}");
        let checked = success(cli("test", &outer, &["--json", "--inner", &choice]));
        assert_eq!(checked["data"]["report"]["outcome"], "verified", "{choice}");
    }
}

/// A 7z the user creates has no entry count or header allowance beyond
/// what an open the user starts reads back: names whose header is over
/// the 2 MiB a background open allows are written, verified and listed.
#[test]
fn a_7z_with_a_header_over_the_background_allowance_is_created_and_reopened() {
    const FILES: usize = 6_000;
    let fixture = Fixture::new();
    let docs = fixture.0.join("a".repeat(100));
    fs::create_dir(&docs).unwrap();
    for index in 0..FILES {
        fs::write(docs.join(format!("{index:05}-{}.txt", "b".repeat(120))), []).unwrap();
    }
    let path = fixture.0.join("names.7z");
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["create", "--format", "7z", "--json"])
        .arg("--")
        .arg(&path)
        .arg(&docs)
        .output()
        .unwrap();
    let report = success(output);
    assert_eq!(report["data"]["report"]["files"], FILES);
    let listed = success(cli("list", &path, &["--json"]));
    assert_eq!(
        listed["data"]["entries"].as_array().unwrap().len(),
        FILES + 1
    );

    // Inside another archive it is the same open the user started: its
    // header used to get the 2 MiB of a background open there, as the
    // outer archive's metadata, charged to the unlimited traversal, made
    // its allowance look finite (#543).
    let bytes = fs::read(&path).unwrap();
    let outer = super::nested::create_zip(&fixture.0, "outer.zip", &[("names.7z", &bytes)]);
    let nested = success(cli("list", &outer, &["--json", "--inner", "0"]));
    assert_eq!(
        nested["data"]["entries"].as_array().unwrap().len(),
        FILES + 1
    );
}

#[test]
fn the_password_command_controls_7z_names_and_keeps_source_archives_intact() {
    use super::passwords::archive_command;

    let fixture = Fixture::new();
    let source = fixture.0.join("source.7z");
    let original = fixture_bytes(include_str!(
        "../../../../tests/fixtures/7zip-26.06-stored.hex"
    ));
    fs::write(&source, &original).unwrap();
    let sealed = fixture.0.join("sealed.7z");
    let key = "sevenz-sentinel-first";
    let key_next = "sevenz-sentinel-second";
    let output = success(archive_command(
        "password",
        &source,
        &[
            "--json",
            "--new-password-stdin",
            "--encrypt-names",
            "--output",
            sealed.to_str().unwrap(),
        ],
        &format!("{key}\n"),
    ));
    assert_eq!(output["data"]["encryption"]["names_encrypted"], true);
    assert!(!output.to_string().contains(key));
    let before = fs::read(&sealed).unwrap();
    assert_eq!(cli("list", &sealed, &[]).status.code(), Some(15));

    let rotated = fixture.0.join("rotated.7z");
    let output = success(archive_command(
        "password",
        &sealed,
        &[
            "--json",
            "--password-stdin",
            "--new-password-stdin",
            "--no-encrypt-names",
            "--output",
            rotated.to_str().unwrap(),
        ],
        &format!("{key}\n{key_next}\n"),
    ));
    assert_eq!(output["data"]["encryption"]["password"], "changed");
    assert_eq!(output["data"]["encryption"]["names_encrypted"], false);
    assert!(!output.to_string().contains(key));
    assert!(!output.to_string().contains(key_next));
    success(cli("list", &rotated, &["--json"]));

    let clear = fixture.0.join("clear.7z");
    let output = success(archive_command(
        "password",
        &rotated,
        &[
            "--json",
            "--password-stdin",
            "--remove-password",
            "--output",
            clear.to_str().unwrap(),
        ],
        &format!("{key_next}\n"),
    ));
    assert_eq!(output["data"]["encryption"]["password"], "removed");
    let extracted = fixture.0.join("extracted");
    success(extract(&clear, &extracted, &[]));
    assert_eq!(
        fs::read(extracted.join("Docs/Guide.txt")).unwrap(),
        b"ArcForge 7z reference fixture\n"
    );
    assert_eq!(fs::read(sealed).unwrap(), before);
    assert_eq!(fs::read(source).unwrap(), original);
}

/// 7z has no value to check a password with. A wrong one ends the command
/// before it makes the folder, so the next try can use the same `--output`.
#[test]
fn a_wrong_7z_password_ends_an_extraction_before_it_writes() {
    let fixture = Fixture::new();
    let path = fixture.0.join("encrypted.7z");
    fs::write(
        &path,
        fixture_bytes(include_str!(
            "../../../../tests/fixtures/7zip-26.04-aes-content.hex"
        )),
    )
    .unwrap();
    let out = fixture.0.join("out");
    let extract = |password: &str, flags: &[&str]| {
        let mut arguments = vec![
            "--json",
            "--password-stdin",
            "--output",
            out.to_str().unwrap(),
        ];
        arguments.extend(flags);
        super::passwords::archive_command("extract", &path, &arguments, password)
    };
    for flags in [&[][..], &["--dry-run"]] {
        let refused = extract("not the password", flags);
        let text = String::from_utf8_lossy(&refused.stderr);
        assert_eq!(refused.status.code(), Some(14), "{text}");
        assert!(!text.contains("not the password"), "{text}");
        assert!(!out.exists(), "{flags:?}");
    }
    let report = success(extract("ArcForge-78-пароль", &[]));
    assert_eq!(report["data"]["report"]["status"], "completed", "{report}");
    assert!(fs::read_dir(&out).unwrap().next().is_some());
}

/// A 7z is saved by the same provider as on the desktop: a delete copies
/// an encrypted block without its password, a new file takes the
/// archive's password, and a missing or wrong password has its own exit
/// code and leaves no file (#78).
#[test]
fn an_encrypted_7z_is_edited_with_its_password_from_standard_input() {
    use std::ffi::OsStr;

    // The password 7-Zip 26.04 was given for the fixture, at its prompt.
    const PASSWORD: &str = "ArcForge-78-пароль";
    let fixture = Fixture::new();
    let path = fixture.0.join("encrypted.7z");
    let original = fixture_bytes(include_str!(
        "../../../../tests/fixtures/7zip-26.04-aes-content.hex"
    ));
    fs::write(&path, &original).unwrap();

    let deleted = fixture.0.join("deleted.7z");
    let report = success(cli(
        "delete",
        &path,
        &[
            "--json",
            "--entry",
            "4",
            "--output",
            deleted.to_str().unwrap(),
        ],
    ));
    assert_eq!(report["kind"], "delete");
    assert_eq!(report["data"]["entries_removed"], 1);
    assert_eq!(report["data"]["retained_copied"], 1);
    // A 7z has no recovery record, so the message does not speak of one.
    let copy = fixture.0.join("copy.7z");
    let saved = cli(
        "delete",
        &path,
        &["--entry", "4", "--output", copy.to_str().unwrap()],
    );
    let text = String::from_utf8(saved.stdout).unwrap();
    assert!(
        text.contains(
            "1 kept file was copied without decoding, so no checksum was compared; Test checks it."
        ),
        "{text}"
    );
    let tested = super::passwords::archive_command(
        "test",
        &deleted,
        &["--json", "--password-stdin"],
        PASSWORD,
    );
    let tested: Value = serde_json::from_slice(&tested.stdout).unwrap();
    assert_eq!(tested["data"]["report"]["outcome"], "verified");

    let disk = fixture.0.join("Added.txt");
    fs::write(&disk, b"added from disk\n").unwrap();
    let updated = fixture.0.join("updated.7z");
    let update = |password: Option<&str>| {
        let mut args: Vec<&OsStr> = vec![
            "update".as_ref(),
            "--json".as_ref(),
            "--output".as_ref(),
            updated.as_os_str(),
        ];
        if password.is_some() {
            args.push("--password-stdin".as_ref());
        }
        args.extend([OsStr::new("--"), path.as_os_str(), disk.as_os_str()]);
        super::passwords::with_stdin(&args, password.unwrap_or_default().as_bytes())
    };
    for (password, code) in [(None, 15), (Some("not the password\n"), 14)] {
        let output = update(password);
        assert_eq!(
            output.status.code(),
            Some(code),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(!text.contains("not the password"), "{text}");
        assert!(!updated.exists());
        assert_eq!(fs::read(&path).unwrap(), original);
    }
    let output = update(Some(PASSWORD));
    let report: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
    assert_eq!(report["data"]["report"]["files_added"], 1, "{report}");
    let listing = success(cli("list", &updated, &["--json"]));
    let added = listing["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"]["display"] == "Added.txt")
        .unwrap();
    assert_eq!(added["encrypted"], true);
    let tested = super::passwords::archive_command(
        "test",
        &updated,
        &["--json", "--password-stdin"],
        PASSWORD,
    );
    let tested: Value = serde_json::from_slice(&tested.stdout).unwrap();
    assert_eq!(tested["data"]["report"]["outcome"], "verified");
    assert_eq!(fs::read(&path).unwrap(), original);
}

/// `--self-extracting` writes a 7z, with no password and no preset.
#[test]
fn self_extracting_needs_a_7z_without_a_password() {
    let fixture = Fixture::new();
    let input = fixture.0.join("input.txt");
    fs::write(&input, b"inside").unwrap();
    let path = fixture.0.join("setup.exe");
    for (args, message) in [
        (
            vec!["--self-extracting", "--json"],
            "does not say the format of the new archive: add '--format'",
        ),
        (
            vec!["--format", "zip", "--self-extracting", "--json"],
            "'--self-extracting' does not apply to zip. It is for 7z",
        ),
        (
            vec![
                "--format",
                "7z",
                "--self-extracting",
                "--password-stdin",
                "--json",
            ],
            "'--self-extracting' cannot be combined with '--password-stdin'",
        ),
        (
            vec![
                "--format",
                "7z",
                "--self-extracting",
                "--preset",
                "Normal",
                "--json",
            ],
            "'--self-extracting' cannot be combined with '--preset'",
        ),
    ] {
        let refused = create_from(&path, &[&input], &args);
        assert_eq!(refused.status.code(), Some(2), "{args:?}");
        let value: Value = serde_json::from_slice(&refused.stderr).unwrap();
        let text = value["data"]["error"]["message"].as_str().unwrap();
        assert!(text.contains(message), "{args:?}: {text}");
    }
    assert!(!path.exists());
}

/// Only the Windows package carries the program a self-extracting archive
/// starts with; elsewhere the CLI says so and writes nothing.
#[cfg(not(windows))]
#[test]
fn self_extracting_archives_are_created_only_on_windows() {
    let fixture = Fixture::new();
    let input = fixture.0.join("input.txt");
    fs::write(&input, b"inside").unwrap();
    let output = fixture.0.join("setup.exe");
    let refused = archive_failure(create_from(
        &output,
        &[&input],
        &["--format", "7z", "--self-extracting", "--json"],
    ));
    let detail = refused["data"]["error"]["detail"].as_str().unwrap();
    assert!(detail.contains("only ArcForge for Windows"), "{detail}");
    assert!(!output.exists());
}

/// On Windows the CLI takes the program from its own folder, as the
/// package installs it, and reports it.
#[cfg(windows)]
#[test]
fn self_extracting_archives_start_with_the_program_beside_the_cli() {
    let fixture = Fixture::new();
    let package = fixture.0.join("package");
    fs::create_dir(&package).unwrap();
    let packaged = package.join("afc.exe");
    fs::copy(env!("CARGO_BIN_EXE_afc"), &packaged).unwrap();
    let input = fixture.0.join("input.txt");
    fs::write(&input, b"inside").unwrap();
    let output = fixture.0.join("setup.exe");
    let create = || {
        Command::new(&packaged)
            .args(["create", "--format", "7z", "--self-extracting", "--json"])
            .arg("--")
            .arg(&output)
            .arg(&input)
            .output()
            .unwrap()
    };
    let missing = create();
    assert_eq!(missing.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("is missing"));
    assert!(!output.exists());

    let machine = if cfg!(target_arch = "aarch64") {
        0xaa64
    } else {
        0x8664
    };
    let program = arcforge_sfx::pe::test_program(machine, 0x400, b"program");
    fs::write(package.join("arcforge-sfx.exe"), &program).unwrap();
    let created = success(create());
    let report = &created["data"]["report"]["self_extracting"];
    assert_eq!(report["program"], "arcforge-sfx.exe");
    assert_eq!(report["program_bytes"], program.len());
    assert_eq!(report["archive_offset"], program.len());
    assert_eq!(
        &fs::read(&output).unwrap()[..program.len()],
        program.as_slice()
    );
    let listing = success(cli(
        "list",
        &output,
        &["--json", "--open-as", &format!("7z@{}", program.len())],
    ));
    assert_eq!(
        listing["data"]["entries"][0]["name"]["display"],
        "input.txt"
    );
}
