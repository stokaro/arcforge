//! Single-file compressed streams through the CLI (#80): files written by
//! the reference tools open, list, test, hash and extract as one file, and
//! `create --format` writes a stream that decodes to the selected file.

use super::*;

const CORPUS: &str = include_str!("../../../../tests/fixtures/stream-corpus.txt");

/// The bytes of one fixture in the independent corpus.
fn corpus(name: &str) -> Vec<u8> {
    let line = CORPUS
        .lines()
        .find(|line| line.split(' ').next() == Some(name))
        .unwrap_or_else(|| panic!("no fixture {name}"));
    fixture_bytes(line.split(' ').nth(3).unwrap_or_default())
}

/// The size and SHA-256 of a corpus payload.
fn payload(name: &str) -> (u64, String) {
    let line = CORPUS
        .lines()
        .find(|line| line.starts_with(&format!("# payload {name} ")))
        .unwrap();
    let mut fields = line.split(' ').skip(3);
    (
        fields.next().unwrap().parse().unwrap(),
        fields.next().unwrap().to_owned(),
    )
}

fn create(sources: &[&Path], args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .arg("create")
        .args(args)
        .arg("--")
        .args(sources)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("run create without a display")
}

#[test]
fn a_reference_gzip_lists_tests_hashes_and_extracts_as_one_file() {
    let fixture = Fixture::new();
    // The header stores "text.txt"; the entry follows the file's own name.
    let path = fixture.0.join("notes.txt.gz");
    fs::write(&path, corpus("gzip/named.gz")).unwrap();
    let (size, sha) = payload("text");

    let info = success(cli("info", &path, &["--json"]));
    assert_eq!(info["data"]["capabilities"]["id"], "gzip");
    assert_eq!(info["data"]["capabilities"]["label"], "gzip stream");
    assert_eq!(info["data"]["entry_count"], 1);
    // The header's name and time are shown, and only as facts.
    let details = &info["data"]["properties"]["format_details"];
    assert_eq!(details[0]["label"], "Stored name");
    assert_eq!(details[0]["value"], "text.txt");
    assert_eq!(details[1]["value"], "2023-11-14 22:13:20 UTC");
    let text = cli("info", &path, &[]);
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("\nStored name: text.txt\n"), "{text}");
    assert!(
        text.contains("\nCheck: CRC-32 and size of each gzip member\n"),
        "{text}"
    );

    let list = cli("list", &path, &[]);
    assert!(list.status.success());
    let text = String::from_utf8(list.stdout).unwrap();
    let row: Vec<_> = text.lines().last().unwrap().split('\t').collect();
    let packed = corpus("gzip/named.gz").len().to_string();
    // gzip records no reliable size, so it is unknown, never 0.
    assert_eq!(row[..4], ["0", "?", packed.as_str(), "deflate"]);
    assert_eq!(row.last(), Some(&"notes.txt"));

    let tested = success(cli("test", &path, &["--json"]));
    assert_eq!(tested["data"]["report"]["outcome"], "verified");

    let hashed = cli("hash", &path, &[]);
    assert!(hashed.status.success());
    assert_eq!(
        String::from_utf8(hashed.stdout).unwrap(),
        format!("{sha}  notes.txt\n")
    );

    let output = fixture.0.join("out");
    let report = success(extract(&path, &output, &[]));
    assert_eq!(report["data"]["report"]["status"], "completed");
    assert_eq!(report["data"]["report"]["crc32_verified"], true);
    let written = fs::read(output.join("notes.txt")).unwrap();
    assert_eq!(written.len() as u64, size);
}

#[test]
fn a_brotli_file_opens_by_its_suffix_and_a_zlib_dictionary_is_refused() {
    let fixture = Fixture::new();
    let brotli = fixture.0.join("page.html.br");
    fs::write(&brotli, corpus("brotli/text.br")).unwrap();
    let tested = cli("test", &brotli, &["--json"]);
    // Brotli has no check value, so a clean decode is not verified.
    assert_eq!(tested.status.code(), Some(11));
    let tested: Value = serde_json::from_slice(&tested.stdout).unwrap();
    assert_eq!(tested["data"]["report"]["outcome"], "unverified");
    assert_eq!(
        tested["data"]["report"]["entries"][0]["reason"],
        "nothing in the archive checks this entry's data"
    );

    let zlib = fixture.0.join("data.zz");
    fs::write(&zlib, corpus("zlib/dictionary.zz")).unwrap();
    let tested = cli("test", &zlib, &["--json"]);
    assert_eq!(tested.status.code(), Some(11));
    let tested: Value = serde_json::from_slice(&tested.stdout).unwrap();
    let entry = &tested["data"]["report"]["entries"][0];
    assert_eq!(entry["result"], "unsupported");
    assert_eq!(
        entry["reason"],
        "the stream needs preset dictionary 1031603946, and dictionaries are not supported"
    );
    let failure = archive_failure(extract(&zlib, &fixture.0.join("out"), &[]));
    assert_eq!(failure["data"]["error"]["kind"], "unsupported", "{failure}");
}

#[test]
fn create_writes_a_deterministic_stream_that_reopens_as_the_selected_file() {
    let fixture = Fixture::new();
    let input = fixture.0.join("report.txt");
    fs::write(&input, "line of text\n".repeat(500)).unwrap();
    let first = fixture.0.join("first.txt.xz");
    let second = fixture.0.join("second.txt.xz");
    for output in [&first, &second] {
        let created = success(create(
            &[&input],
            &[
                "--json",
                "--format",
                "xz",
                "--level",
                "3",
                "--output",
                output.to_str().unwrap(),
            ],
        ));
        assert_eq!(created["data"]["report"]["format"], "xz");
        assert_eq!(created["data"]["report"]["files"], 1);
    }
    assert_eq!(fs::read(&first).unwrap(), fs::read(&second).unwrap());
    let info = success(cli("info", &first, &["--json"]));
    assert_eq!(info["data"]["capabilities"]["id"], "xz");
    let output = fixture.0.join("out");
    success(extract(&first, &output, &[]));
    assert_eq!(
        fs::read(output.join("first.txt")).unwrap(),
        fs::read(&input).unwrap()
    );

    let text = create(
        &[&input],
        &[
            "--format",
            "gzip",
            "--output",
            fixture.0.join("r.gz").to_str().unwrap(),
        ],
    );
    assert!(text.status.success());
    assert!(
        String::from_utf8(text.stdout)
            .unwrap()
            .contains(" from one file: gzip level 6, "),
    );
}

#[test]
fn create_refuses_stream_options_it_cannot_honor_before_writing() {
    let fixture = Fixture::new();
    let input = fixture.0.join("a.txt");
    let other = fixture.0.join("b.txt");
    fs::write(&input, b"a").unwrap();
    fs::write(&other, b"b").unwrap();
    let output = fixture.0.join("out.gz");
    let target = output.to_str().unwrap();
    for (args, message) in [
        (
            vec!["--format", "gzip", "--level", "10"],
            "gzip --level must be an integer from 1 to 9",
        ),
        (
            vec!["--format", "zstd", "--level", "3"],
            "Zstandard offers --level 1 only",
        ),
        (
            vec!["--format", "compress"],
            "reads Unix compress (.Z) streams and does not write them",
        ),
        (
            vec!["--format", "unknown"],
            "--format must be zip, 7z, rar, rar4, tar, tar.gz, tar.bz2, tar.xz, tar.zst, tar.lz, tar.br, tar.zz, gzip",
        ),
        (
            vec!["--format", "gzip", "--compression", "stored"],
            "apply to ZIP only",
        ),
    ] {
        let mut all = args.clone();
        all.extend(["--output", target]);
        let result = create(&[&input], &all);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&result.stdout).contains(message)
                || String::from_utf8_lossy(&result.stderr).contains(message),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let separate = create(
        &[&input],
        &[
            "--format",
            "gzip",
            "--separate-into",
            fixture.0.to_str().unwrap(),
        ],
    );
    assert_eq!(separate.status.code(), Some(2));
    // Two inputs cannot share one stream.
    let two = create(
        &[&input, &other],
        &["--json", "--format", "gzip", "--output", target],
    );
    let failure = archive_failure(two);
    assert!(
        failure["data"]["error"]["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("holds one file"),
        "{failure}"
    );
    assert!(!output.exists());
}

#[test]
fn info_export_and_dry_run_describe_a_stream_as_it_is() {
    let fixture = Fixture::new();
    let gzip = fixture.0.join("notes.txt.gz");
    fs::write(&gzip, corpus("gzip/no-name.gz")).unwrap();
    let (size, _) = payload("text");

    // gzip records no size, so the total is unknown, and a stream takes no
    // edits, so it is read only although the format can be created.
    let text = String::from_utf8(cli("info", &gzip, &[]).stdout).unwrap();
    assert!(text.contains("\nUncompressed bytes: Unknown\n"), "{text}");
    assert!(text.contains("\nRead-only: yes\n"), "{text}");
    let info = success(cli("info", &gzip, &["--json"]));
    assert_eq!(info["data"]["uncompressed_size"], Value::Null);

    // Exporting the one file works without a recorded size, and for a
    // format without a check it is written unverified, as extraction does.
    for (name, fixture_name, verified) in [
        ("notes.txt.gz", "gzip/no-name.gz", true),
        ("page.html.br", "brotli/text.br", false),
    ] {
        let path = fixture.0.join(name);
        fs::write(&path, corpus(fixture_name)).unwrap();
        let inventory = success(cli("inventory", &path, &[]));
        let view = inventory["view_revision"].as_str().unwrap();
        let output = fixture.0.join(format!("{name}.out"));
        let result = success(export_entry(&path, &output, "0", view, &[]));
        assert_eq!(result["data"]["bytes_written"], size, "{name}");
        assert_eq!(result["data"]["crc32_verified"], verified, "{name}");
        assert_eq!(fs::metadata(&output).unwrap().len(), size);
    }

    // The dry run shows the stream policy, not the ZIP metadata mapping.
    let input = fixture.0.join("report.txt");
    fs::write(&input, "text\n").unwrap();
    let target = fixture.0.join("report.txt.xz");
    let args = [
        "--dry-run",
        "--format",
        "xz",
        "--output",
        target.to_str().unwrap(),
    ];
    let text = String::from_utf8(create(&[&input], &args).stdout).unwrap();
    assert!(
        text.contains("One file as XZ level 6, without a ZIP."),
        "{text}"
    );
    assert!(!text.contains("Keep disk mode"), "{text}");
    assert!(!text.contains("DOS"), "{text}");
    let mut json_args = vec!["--json"];
    json_args.extend(args);
    let plan = success(create(&[&input], &json_args));
    assert!(
        plan["data"]["metadata_policy"]["summary"]
            .as_str()
            .unwrap_or_default()
            .starts_with("A stream stores the file's data only"),
        "{plan}"
    );
    assert!(
        plan["data"]["plan"].get("metadata_policy").is_none(),
        "{plan}"
    );
    assert!(
        plan["data"]["plan"]["items"][0].get("metadata").is_none(),
        "{plan}"
    );
    assert!(!target.exists());
}

#[cfg(unix)]
#[test]
fn a_stream_whose_name_another_system_reserves_still_extracts() {
    let fixture = Fixture::new();
    for (name, payload_name) in [
        ("backup-10:15.sql.gz", "backup-10_15.sql"),
        ("con.txt.gz", "_con.txt"),
    ] {
        let path = fixture.0.join(name);
        fs::write(&path, corpus("gzip/no-name.gz")).unwrap();
        let output = fixture.0.join(format!("out-{payload_name}"));
        let report = success(extract(&path, &output, &[]));
        assert_eq!(report["data"]["report"]["status"], "completed", "{name}");
        assert!(output.join(payload_name).is_file(), "{name}");
    }
}

#[test]
fn extract_has_no_size_limit_unless_a_flag_sets_one() {
    let fixture = Fixture::new();
    let path = fixture.0.join("zeros.bin.gz");
    fs::write(&path, corpus("gzip/zeros.gz")).unwrap();
    let (size, _) = payload("zeros");

    // gzip records no size. Without a flag the whole stream is written.
    let output = fixture.0.join("all");
    let report = success(extract(&path, &output, &[]));
    assert_eq!(report["data"]["report"]["status"], "completed");
    assert_eq!(fs::metadata(output.join("zeros.bin")).unwrap().len(), size);

    // A script that wants a cap sets one; the partial file is reported.
    let output = fixture.0.join("capped");
    let failed = archive_failure(extract(&path, &output, &["--max-entry-bytes", "1048576"]));
    assert_eq!(failed["data"]["error"]["kind"], "limit_exceeded");
    let extraction = &failed["data"]["extraction"];
    assert_eq!(extraction["status"], "failed");
    assert_eq!(extraction["incomplete"]["bytes_written"], 1_048_576);
}
