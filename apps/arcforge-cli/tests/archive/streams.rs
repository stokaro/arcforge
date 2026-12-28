//! Single-file compressed streams through the CLI (#80): files written by
//! the reference tools open, list, test, hash and extract as one file, and
//! `create --format` writes a stream that decodes to the selected file.

use sha2::{Digest, Sha256};

use super::*;

const CORPUS: &str = include_str!("../../../../tests/fixtures/stream-corpus.txt");
const DICTIONARIES: &str = include_str!("../../../../tests/fixtures/zstd-dictionary.txt");

/// The bytes of one fixture in the independent corpus.
fn corpus(name: &str) -> Vec<u8> {
    let line = CORPUS
        .lines()
        .find(|line| line.split(' ').next() == Some(name))
        .unwrap_or_else(|| panic!("no fixture {name}"));
    fixture_bytes(line.split(' ').nth(3).unwrap_or_default())
}

/// The bytes of one Zstandard dictionary fixture and the third field of its
/// line.
fn dictionary_fixture(name: &str) -> (Vec<u8>, &'static str) {
    let line = DICTIONARIES
        .lines()
        .find(|line| line.split(' ').next() == Some(name))
        .unwrap_or_else(|| panic!("no fixture {name}"));
    let mut fields = line.split(' ').skip(2);
    let expected = fields.next().unwrap();
    (fixture_bytes(fields.next().unwrap()), expected)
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

/// `create --each FOLDER ARGS -- SOURCES`
fn create_each(folder: &str, sources: &[&Path], args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["create", "--each", folder])
        .args(args)
        .arg("--")
        .args(sources)
        .output()
        .expect("run create without a display")
}

fn create(archive: &Path, sources: &[&Path], args: &[&str]) -> Output {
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

#[test]
fn raw_streams_require_an_explicit_choice_and_report_unchecked_bytes() {
    let fixture = Fixture::new();
    let (size, sha) = payload("text");
    for (format, name) in [("deflate-raw", "text.deflate"), ("lzma2-raw", "text.lzma2")] {
        let path = fixture.0.join(name);
        fs::write(&path, corpus(&format!("{format}/{name}"))).unwrap();
        assert!(!cli("list", &path, &[]).status.success());
        let info = success(cli("info", &path, &["--open-as", format, "--json"]));
        assert_eq!(info["data"]["capabilities"]["id"], format);
        let details = &info["data"]["properties"]["format_details"];
        assert_eq!(details[0]["label"], "Check");
        assert_eq!(details[0]["value"], "None");
        if format == "lzma2-raw" {
            assert_eq!(details[1]["label"], "Dictionary");
            assert_eq!(details[1]["value"], "8 MiB");
        }
        let tested = cli("test", &path, &["--open-as", format, "--json"]);
        assert_eq!(tested.status.code(), Some(11));
        let tested: Value = serde_json::from_slice(&tested.stdout).unwrap();
        assert_eq!(tested["data"]["report"]["outcome"], "unverified");
        let preview = success(cli(
            "preview",
            &path,
            &["--open-as", format, "--entry", "0", "--json"],
        ));
        assert_eq!(preview["data"]["preview"]["crc32_verified"], false);
        let hashed = cli("hash", &path, &["--open-as", &format!("{format}@0")]);
        assert_eq!(hashed.status.code(), Some(11));
        assert!(String::from_utf8_lossy(&hashed.stderr).contains("unconfirmed"));
        assert_eq!(
            String::from_utf8(hashed.stdout).unwrap(),
            format!("{sha}  text\n")
        );
        let output = fixture.0.join(format);
        let report = success(extract(&path, &output, &["--open-as", format]));
        assert_eq!(report["data"]["report"]["crc32_verified"], false);
        assert_eq!(fs::metadata(output.join("text")).unwrap().len(), size);
    }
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
        "the stream needs preset dictionary 1031603946, which ArcForge does not have"
    );
    let failure = archive_failure(extract(&zlib, &fixture.0.join("out"), &[]));
    assert_eq!(failure["data"]["error"]["kind"], "unsupported", "{failure}");
}

/// LZ4 frames that the reference tool wrote (#1082). Only a checksum of the
/// content makes a test say verified, and a dictionary cannot be given.
#[test]
fn lz4_frames_list_test_and_extract_and_name_what_is_missing() {
    let fixture = Fixture::new();
    let path = fixture.0.join("notes.txt.lz4");
    let (size, sha) = payload("text");
    for (name, checked) in [
        ("lz4/checksums.lz4", true),
        ("lz4/skippable.lz4", true),
        ("lz4/block-checks.lz4", false),
        ("lz4/legacy.lz4", false),
    ] {
        fs::write(&path, corpus(name)).unwrap();
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["capabilities"]["id"], "lz4", "{name}");
        assert_eq!(info["data"]["capabilities"]["label"], "LZ4 stream");
        let list = cli("list", &path, &[]);
        let text = String::from_utf8(list.stdout).unwrap();
        let row: Vec<_> = text.lines().last().unwrap().split('\t').collect();
        assert_eq!((row[1], row[3]), ("?", "lz4"), "{name}");
        let tested = cli("test", &path, &["--json"]);
        assert_eq!(tested.status.code(), Some(if checked { 0 } else { 11 }));
        let tested: Value = serde_json::from_slice(&tested.stdout).unwrap();
        let outcome = if checked { "verified" } else { "unverified" };
        assert_eq!(tested["data"]["report"]["outcome"], outcome, "{name}");
        let output = fixture.0.join(name.replace('/', "-"));
        let report = success(extract(&path, &output, &[]));
        assert_eq!(report["data"]["report"]["status"], "completed");
        assert_eq!(report["data"]["report"]["crc32_verified"], checked);
        let written = fs::read(output.join("notes.txt")).unwrap();
        assert_eq!(written.len() as u64, size);
        assert_eq!(format!("{:x}", Sha256::digest(&written)), sha);
    }

    // A cut file and a wrong checksum are damage, and no file is kept.
    let whole = corpus("lz4/checksums.lz4");
    let mut wrong = whole.clone();
    *wrong.last_mut().unwrap() ^= 1;
    for (bytes, reason) in [
        (&whole[..whole.len() - 1], "ends before its last member"),
        (&wrong[..], "LZ4 content checksum"),
    ] {
        fs::write(&path, bytes).unwrap();
        let tested = cli("test", &path, &["--json"]);
        assert_eq!(tested.status.code(), Some(10));
        let tested: Value = serde_json::from_slice(&tested.stdout).unwrap();
        let entry = &tested["data"]["report"]["entries"][0];
        assert_eq!(entry["result"], "damaged", "{entry}");
        assert!(
            entry["reason"].as_str().unwrap().contains(reason),
            "{entry}"
        );
        let output = fixture.0.join(reason);
        assert_eq!(extract(&path, &output, &[]).status.code(), Some(11));
        assert!(!output.join("notes.txt").exists());
    }

    // The frame does not name its dictionary, and the damage it would
    // otherwise be cannot be told from it.
    fs::write(&path, corpus("lz4/dictionary.lz4")).unwrap();
    let tested = cli("test", &path, &["--json"]);
    assert_eq!(tested.status.code(), Some(11));
    let tested: Value = serde_json::from_slice(&tested.stdout).unwrap();
    let entry = &tested["data"]["report"]["entries"][0];
    assert_eq!(entry["result"], "unsupported", "{entry}");
    assert!(
        entry["reason"].as_str().unwrap().contains("dictionary"),
        "{entry}"
    );
}

/// A Zstandard frame that names a dictionary exits 18 with the name to give
/// it under, and reads with the file `--sidecar` names (#380).
#[test]
fn a_zstd_dictionary_is_given_with_sidecar() {
    let fixture = Fixture::new();
    let (frame, _) = dictionary_fixture("zstd/with-dictionary.zst");
    let (dictionary, expected) = dictionary_fixture("zstd/dictionary.dict");
    let id = expected.strip_prefix("dictionary:").unwrap();
    let (other, _) = dictionary_fixture("zstd/other.dict");
    let path = fixture.0.join("notes.txt.zst");
    fs::write(&path, frame).unwrap();
    let trained = fixture.0.join("trained.dict");
    fs::write(&trained, dictionary).unwrap();
    let wrong = fixture.0.join("other.dict");
    fs::write(&wrong, other).unwrap();
    let name = format!("dictionary {id}");

    let refused = |output: Output| {
        assert_eq!(
            output.status.code(),
            Some(18),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stderr).expect("structured failure")
    };
    let value = refused(cli("list", &path, &["--json"]));
    let refusal = &value["data"]["open_failure"];
    assert_eq!(refusal["kind"], "sidecar_denied", "{value}");
    assert_eq!(refusal["sidecar_kind"], "Zstandard dictionary");
    assert_eq!(refusal["reference"], name.as_str());
    assert_eq!(refusal["selectable"], true);
    let text = cli("list", &path, &[]);
    assert_eq!(text.status.code(), Some(18));
    let stderr = String::from_utf8_lossy(&text.stderr);
    // The name has a space, so the hint quotes it for the platform's shell.
    let hint = if cfg!(unix) {
        format!("--sidecar $'dictionary {id}'=PATH")
    } else {
        format!("--sidecar \"dictionary {id}=PATH\"")
    };
    assert!(stderr.contains(&hint), "{stderr}");

    let given = format!("{name}={}", wrong.display());
    let value = refused(cli("list", &path, &["--json", "--sidecar", &given]));
    let reason = value["data"]["open_failure"]["reason"].as_str().unwrap();
    assert!(reason.contains("is dictionary"), "{reason}");

    let given = format!("{name}={}", trained.display());
    let info = success(cli("info", &path, &["--json", "--sidecar", &given]));
    let details = info["data"]["properties"]["format_details"]
        .as_array()
        .unwrap();
    assert!(
        details
            .iter()
            .any(|detail| detail["label"] == "Dictionary ID" && detail["value"] == id),
        "{details:?}"
    );
    let tested = success(cli("test", &path, &["--json", "--sidecar", &given]));
    assert_eq!(tested["data"]["report"]["outcome"], "verified", "{tested}");
    let output = fixture.0.join("out");
    let extracted = success(extract(&path, &output, &["--sidecar", &given]));
    assert_eq!(extracted["data"]["report"]["status"], "completed");
    let (size, sha) = payload("text");
    let written = fs::metadata(output.join("notes.txt")).unwrap().len();
    assert_eq!(written, size);
    let hashed = cli("hash", &path, &["--sidecar", &given]);
    assert_eq!(
        String::from_utf8(hashed.stdout).unwrap(),
        format!("{sha}  notes.txt\n"),
        "the payload the reference tool compressed"
    );
}

/// `--each DIR --format FORMAT` compresses each selected file on
/// its own (#379). A selected folder refuses the batch before anything is
/// written, unless `--skip-problems` lists it as skipped.
#[test]
fn each_compresses_every_selected_file_into_a_stream_of_its_own() {
    let fixture = Fixture::new();
    let first = fixture.0.join("a.txt");
    let second = fixture.0.join("b.txt");
    fs::write(&first, "first file\n".repeat(200)).unwrap();
    fs::write(&second, b"second file").unwrap();
    let folder = fixture.0.join("Photos");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("beach.jpg"), b"jpeg").unwrap();
    let outputs = fixture.0.join("outputs");
    fs::create_dir(&outputs).unwrap();
    let directory = outputs.to_str().unwrap();
    let sources = [first.as_path(), second.as_path(), folder.as_path()];

    let preview = success(create_each(
        directory,
        &sources,
        &["--json", "--dry-run", "--format", "xz"],
    ));
    assert_eq!(preview["kind"], "create-batch-plan");
    let plan = &preview["data"]["plan"];
    assert_eq!(plan["output"]["kind"], "stream");
    assert_eq!(plan["output"]["format"], "xz");
    let names: Vec<_> = plan["archives"]
        .as_array()
        .unwrap()
        .iter()
        .map(|planned| planned["filename"].clone())
        .collect();
    assert_eq!(names, [Value::Null, "a.txt.xz".into(), "b.txt.xz".into()]);
    let skipped = &plan["archives"][0]["inputs"]["items"][0];
    assert_eq!(skipped["path"], "Photos/");
    assert_eq!(skipped["action"], "skip");
    assert_eq!(skipped["reason"]["kind"], "folder_in_stream");
    // A stream stores no time or permissions, so no ZIP metadata is shown.
    assert!(
        plan["archives"][1]["inputs"]["items"][0]
            .get("metadata")
            .is_none()
    );
    assert_eq!(
        preview["data"]["blocked"]["kind"], "input_unavailable",
        "{preview}"
    );
    assert!(fs::read_dir(&outputs).unwrap().next().is_none());

    // The folder refuses the batch, and nothing is written.
    let refused = archive_failure(create_each(
        directory,
        &sources,
        &["--json", "--format", "xz"],
    ));
    let error = &refused["data"]["error"];
    assert_eq!(error["kind"], "input_unavailable", "{refused}");
    assert_eq!(
        error["detail"]["reason"],
        "is a folder, and a compressed file holds one file"
    );
    assert_eq!(
        Path::new(error["detail"]["path"].as_str().unwrap()),
        folder.as_path()
    );
    assert!(fs::read_dir(&outputs).unwrap().next().is_none());

    let created = incomplete(create_each(
        directory,
        &sources,
        &[
            "--json",
            "--format",
            "xz",
            "--level",
            "1",
            "--skip-problems",
        ],
    ));
    assert_eq!(created["kind"], "create-batch");
    assert_eq!(created["data"]["output"]["format"], "xz");
    assert_eq!(created["data"]["skipped"], 1);
    let archives = created["data"]["archives"].as_array().unwrap();
    assert_eq!(archives.len(), 2);
    for (report, input, name) in [
        (&archives[0], &first, "a.txt.xz"),
        (&archives[1], &second, "b.txt.xz"),
    ] {
        assert_eq!(report["format"], "xz");
        assert_eq!(
            Path::new(report["destination"].as_str().unwrap()),
            outputs.join(name)
        );
        let extracted = fixture.0.join(format!("extracted-{name}"));
        success(extract(&outputs.join(name), &extracted, &[]));
        assert_eq!(
            fs::read(extracted.join(input.file_name().unwrap())).unwrap(),
            fs::read(input).unwrap()
        );
    }
    let mut written: Vec<_> = fs::read_dir(&outputs)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    written.sort();
    assert_eq!(written, ["a.txt.xz", "b.txt.xz"]);

    // The text report names each file; an existing name refuses the batch.
    let again = create_each(
        directory,
        &sources,
        &["--format", "gzip", "--skip-problems"],
    );
    assert_eq!(again.status.code(), Some(11), "{again:?}");
    let text = String::from_utf8(again.stdout).unwrap();
    assert!(text.contains("a.txt.gz ("), "{text}");
    assert!(text.contains("Skipped 1 inputs."), "{text}");
    let taken = create_each(
        directory,
        &sources,
        &["--format", "gzip", "--skip-problems"],
    );
    assert_eq!(taken.status.code(), Some(4));
    assert_eq!(
        fs::read(&first).unwrap(),
        "first file\n".repeat(200).as_bytes()
    );
    assert_eq!(fs::read(folder.join("beach.jpg")).unwrap(), b"jpeg");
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
            output,
            &[&input],
            &["--json", "--format", "xz", "--level", "3"],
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

    let text = create(&fixture.0.join("r.gz"), &[&input], &["--format", "gzip"]);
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
    let output = fixture.0.join("out");
    let target = output.to_str().unwrap();
    for (args, message) in [
        (
            vec!["--format", "gzip", "--level", "10"],
            "the level of gzip is 1 to 9",
        ),
        (
            vec!["--format", "zstd", "--level", "4"],
            "the level of zstd is 1 to 3",
        ),
        (
            vec!["--format", "compress"],
            "brotli or lzip, not 'compress'",
        ),
        (vec!["--format", "lz4"], "brotli or lzip, not 'lz4'"),
        (
            vec!["--format", "unknown"],
            "'--format' takes zip, cab, wim, 7z",
        ),
        (
            vec!["--format", "gzip", "--compression", "stored"],
            "'--compression' does not apply to gzip. It is for zip",
        ),
    ] {
        let result = create(Path::new(target), &[&input], &args);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&result.stdout).contains(message)
                || String::from_utf8_lossy(&result.stderr).contains(message),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
    // The name alone asks for a format that is only read.
    for (name, format) in [("out.Z", "compress"), ("out.lz4", "lz4")] {
        let only_read = create(&fixture.0.join(name), &[&input], &[]);
        assert_eq!(only_read.status.code(), Some(2));
        let said = String::from_utf8_lossy(&only_read.stderr);
        let message = format!("ArcForge reads {format} and does not write it");
        assert!(said.contains(&message), "{said}");
    }
    // A compressed TAR is not written per input.
    let separate = create_each(
        fixture.0.to_str().unwrap(),
        &[&input],
        &["--format", "tar.gz"],
    );
    assert_eq!(separate.status.code(), Some(2));
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&separate.stdout),
        String::from_utf8_lossy(&separate.stderr)
    );
    assert!(
        said.contains("'--each' does not apply to tar.gz. It is for zip, gzip,"),
        "{said}"
    );
    // Two inputs cannot share one stream.
    let two = create(
        Path::new(target),
        &[&input, &other],
        &["--json", "--format", "gzip"],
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
fn preview_and_extraction_report_what_the_stream_verified() {
    let fixture = Fixture::new();
    let crc64 = corpus("xz/crc64.xz");
    let unchecked = corpus("xz/no-check.xz");
    for (name, source, checked) in [
        ("crc64.xz", crc64.clone(), true),
        ("sha256.xz", corpus("xz/sha256.xz"), true),
        ("no-check.xz", unchecked.clone(), false),
        ("mixed.xz", [crc64, unchecked].concat(), false),
    ] {
        let path = fixture.0.join(name);
        fs::write(&path, &source).unwrap();

        let preview = cli("preview", &path, &["--entry", "0"]);
        assert!(preview.status.success(), "{name}: {:?}", preview.stderr);
        let text = String::from_utf8(preview.stdout).unwrap();
        assert!(
            text.contains(&format!("Data verified: {checked}")),
            "{name}: {text}"
        );
        assert!(!text.contains("CRC32 verified"), "{name}: {text}");
        let json = success(cli("preview", &path, &["--entry", "0", "--json"]));
        assert_eq!(
            json["data"]["preview"]["crc32_verified"], checked,
            "{name}: {json}"
        );

        let destination = fixture.0.join(format!("{name}.out"));
        let output = cli(
            "extract",
            &path,
            &["--output", destination.to_str().unwrap()],
        );
        assert!(output.status.success(), "{name}: {:?}", output.stderr);
        let text = String::from_utf8(output.stdout).unwrap();
        assert_eq!(
            text.contains("Data verified for all extracted files."),
            checked,
            "{name}: {text}"
        );
        assert!(!text.contains("CRC32 verified"), "{name}: {text}");
        assert_eq!(fs::read(&path).unwrap(), source);
    }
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
    let args = ["--dry-run", "--format", "xz"];
    let text = String::from_utf8(create(&target, &[&input], &args).stdout).unwrap();
    assert!(
        text.contains("One file as XZ level 6, without a ZIP."),
        "{text}"
    );
    assert!(!text.contains("Keep disk mode"), "{text}");
    assert!(!text.contains("DOS"), "{text}");
    let mut json_args = vec!["--json"];
    json_args.extend(args);
    let plan = success(create(&target, &[&input], &json_args));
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

/// A Zstandard frame of the corpus whose header declares a 2 GiB window,
/// as `zstd --long=31` writes from a pipe, with no content size. Decoding
/// it takes the window, 256 KiB for two blocks and 2 MiB of tables.
fn zstd_with_2_gib_window() -> Vec<u8> {
    let mut bytes = corpus("zstd/checksum.zst");
    // The frame header: a checksum, no content size, then the window
    // descriptor, whose exponent 21 is 2^31 bytes.
    assert_eq!(bytes[4], 0x04);
    bytes[5] = 21 << 3;
    bytes
}

/// A decoder takes the memory its data needs. `--max-memory-bytes` sets
/// the most it may take; past it the command stops before decoding, names
/// the amount and the option, and writes nothing.
#[test]
fn a_window_past_the_memory_option_is_refused_with_the_amount() {
    let fixture = Fixture::new();
    let path = fixture.0.join("long.txt.zst");
    fs::write(&path, zstd_with_2_gib_window()).unwrap();

    let output = cli("test", &path, &["--max-memory-bytes", "1048576"]);
    assert_eq!(output.status.code(), Some(4));
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(
        text.contains("decoding needs 2 GiB of memory, more than the 1 MiB allowed"),
        "{text}"
    );
    assert!(
        text.contains("To decode it, give --max-memory-bytes 2149842945 or more."),
        "{text}"
    );

    let destination = fixture.0.join("out");
    let output = extract(&path, &destination, &["--max-memory-bytes", "1048576"]);
    assert_eq!(output.status.code(), Some(4));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value["data"]["error"]["kind"], "memory_needed");
    assert_eq!(
        value["data"]["error"]["detail"],
        json!({"needed": 2_149_842_945_u64, "limit": {"kind": "allowed", "bytes": 1_048_576}})
    );
    assert!(!destination.exists());

    // lzip with a 512 MiB dictionary records its size in its trailer, so
    // its window is the size of its data and fits in 1 MiB.
    let mut lzip = corpus("lzip/text.lz");
    lzip[5] = 29;
    let path = fixture.0.join("notes.txt.lz");
    fs::write(&path, lzip).unwrap();
    let (_, sha) = payload("text");
    let hashed = cli("hash", &path, &["--max-memory-bytes", "1048576"]);
    assert!(
        hashed.status.success(),
        "{}",
        String::from_utf8_lossy(&hashed.stderr)
    );
    assert_eq!(
        String::from_utf8(hashed.stdout).unwrap(),
        format!("{sha}  notes.txt\n")
    );
}

/// Use the native memory prompt fixture. An explicit CLI allowance is
/// local to one invocation, including the exact lower boundary.
#[test]
fn extracting_after_memory_consent_uses_only_the_requested_budget() {
    let fixture = Fixture::new();
    let path = fixture.0.join("Long Window.zst");
    let input = fixture_bytes(include_str!(
        "../../../../tests/fixtures/long-window-zstd.hex"
    ));
    fs::write(&path, &input).unwrap();
    let needed = 514 * 1024 * 1024 + 256 * 1024 + 1;
    let below = (needed - 1).to_string();
    for dir in ["before", "after"] {
        let rejected = fixture.0.join(dir);
        let output = extract(&path, &rejected, &["--max-memory-bytes", &below]);
        let error = archive_failure(output);
        assert_eq!(error["data"]["error"]["kind"], "memory_needed");
        assert_eq!(error["data"]["error"]["detail"]["needed"], needed);
        assert!(!rejected.exists());
        if dir == "before" {
            let out = fixture.0.join("approved");
            success(extract(
                &path,
                &out,
                &["--max-memory-bytes", &needed.to_string()],
            ));
            assert_eq!(
                fs::read(out.join("Long Window")).unwrap(),
                b"Field notes, kept in a frame with a 512 MiB window.\n"
            );
        }
    }
    assert_eq!(fs::read(path).unwrap(), input);
}
