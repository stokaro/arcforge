//! TAR through the CLI (#79): `create --format tar.gz` writes an archive
//! that lists, tests and extracts, and delete and rename save it through
//! the same review the other providers use.

use super::*;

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

fn names(archive: &Path) -> Vec<String> {
    let listed = success(cli("list", archive, &["--json"]));
    listed["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"]["display"].as_str().unwrap().to_owned())
        .collect()
}

fn id(archive: &Path, name: &str) -> String {
    let listed = success(cli("list", archive, &["--json"]));
    listed["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"]["display"] == name)
        .unwrap_or_else(|| panic!("{name} is listed"))["id"]
        .to_string()
}

fn sample(fixture: &Fixture) -> PathBuf {
    let root = fixture.0.join("Field Notes");
    fs::create_dir_all(root.join("Journal")).unwrap();
    fs::write(root.join("readings.csv"), b"time,depth\n".repeat(400)).unwrap();
    fs::write(root.join("Journal/monday.txt"), b"calm water\n").unwrap();
    fs::write(root.join("Journal/tuesday.txt"), b"wind from the west\n").unwrap();
    root
}

#[test]
fn a_new_tar_gz_lists_tests_extracts_and_saves_edits() {
    let fixture = Fixture::new();
    let source = sample(&fixture);
    let archive = fixture.0.join("notes.tar.gz");

    let plan = create(
        &archive,
        &[&source],
        &["--format", "tar.gz", "--tar-format", "gnu", "--dry-run"],
    );
    assert!(plan.status.success());
    let plan = String::from_utf8(plan.stdout).unwrap();
    assert!(plan.contains("A TAR archive: GNU · gzip 6.\n"), "{plan}");
    assert!(!archive.exists());

    let created = success(create(
        &archive,
        &[&source],
        &["--json", "--format", "tar.gz", "--tar-format", "gnu"],
    ));
    assert_eq!(created["data"]["report"]["format"], "tar-gnu");
    assert_eq!(created["data"]["report"]["files"], 3);

    let info = success(cli("info", &archive, &["--json"]));
    assert_eq!(info["data"]["capabilities"]["id"], "tar-gnu");
    let operations = info["data"]["capabilities"]["operations"]
        .as_array()
        .unwrap();
    for operation in ["delete", "rename", "save_copy", "replace_archive", "test"] {
        assert!(
            operations.iter().any(|value| value == operation),
            "{operation}"
        );
    }
    assert_eq!(
        names(&archive),
        [
            "Field Notes/",
            "Field Notes/Journal/",
            "Field Notes/Journal/monday.txt",
            "Field Notes/Journal/tuesday.txt",
            "Field Notes/readings.csv",
        ]
    );
    let tested = success(cli("test", &archive, &["--json"]));
    assert_eq!(tested["data"]["report"]["outcome"], "verified");

    // Delete into a new copy; the source stays as it was.
    let original = fs::read(&archive).unwrap();
    let deleted = fixture.0.join("deleted.tar.gz");
    let report = success(cli(
        "delete",
        &archive,
        &[
            "--json",
            "--entry",
            &id(&archive, "Field Notes/Journal/monday.txt"),
            "--output",
            deleted.to_str().unwrap(),
        ],
    ));
    assert_eq!(report["data"]["entries_removed"], 1);
    assert_eq!(fs::read(&archive).unwrap(), original);
    assert!(!names(&deleted).contains(&"Field Notes/Journal/monday.txt".to_owned()));

    // A rename is reviewed first and saved in place with the review's ID.
    let args = |extra: &[&str]| {
        let mut args = vec![
            "--folder",
            "Field Notes/Journal",
            "--name",
            "Diary",
            "--in-place",
        ];
        args.extend_from_slice(extra);
        args.into_iter().map(str::to_owned).collect::<Vec<_>>()
    };
    let review = cli(
        "rename",
        &deleted,
        &args(&["--dry-run"])
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    );
    assert!(review.status.success());
    let review = String::from_utf8(review.stdout).unwrap();
    assert!(
        review.starts_with("TAR (GNU) metadata review\n"),
        "{review}"
    );
    // ArcForge's own gzip stream is written again as it is.
    assert!(
        review.contains(
            "Compressed stream · gzip, level 6\n  Keeps · operating system 255, extra flags 0\n"
        ),
        "{review}"
    );
    assert!(!review.contains("Changes ·"), "{review}");
    let review = success(cli(
        "rename",
        &deleted,
        &args(&["--dry-run", "--json"])
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    ));
    assert_eq!(review["data"]["stream"]["format"], "gzip");
    assert_eq!(review["data"]["stream"]["level"], 6);
    assert_eq!(review["data"]["stream"]["changes"], serde_json::json!([]));
    let review_id = review["data"]["review_id"].as_str().unwrap().to_owned();
    let saved = success(cli(
        "rename",
        &deleted,
        &args(&["--json", "--expect-rewrite", &review_id])
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    ));
    assert_eq!(saved["data"]["entries_renamed"], 2);
    assert_eq!(
        names(&deleted),
        [
            "Field Notes/",
            "Field Notes/Diary/",
            "Field Notes/Diary/tuesday.txt",
            "Field Notes/readings.csv",
        ]
    );
    let output = fixture.0.join("out");
    success(extract(&deleted, &output, &[]));
    assert_eq!(
        fs::read(output.join("Field Notes/Diary/tuesday.txt")).unwrap(),
        b"wind from the west\n"
    );
    assert_eq!(
        fs::read(output.join("Field Notes/readings.csv")).unwrap(),
        b"time,depth\n".repeat(400)
    );
}

#[test]
fn tar_create_options_are_checked_before_writing() {
    let fixture = Fixture::new();
    let source = sample(&fixture);
    let archive = fixture.0.join("bad.out");
    for (args, message) in [
        (
            vec!["--format", "tar", "--level", "3"],
            "'--level' does not apply to tar. It is for",
        ),
        (
            vec!["--format", "zip", "--tar-format", "gnu"],
            "'--tar-format' does not apply to zip. It is for tar, tar.gz,",
        ),
        (
            vec!["--format", "tar.Z"],
            "tar.lz, gzip, zlib, bzip2, xz, zstd, brotli or lzip, not 'tar.Z'",
        ),
        (
            vec!["--format", "tar.lz4"],
            "tar.lz, gzip, zlib, bzip2, xz, zstd, brotli or lzip, not 'tar.lz4'",
        ),
        (
            vec!["--format", "tar.gz", "--level", "12"],
            "the level of tar.gz is 1 to 9",
        ),
        (
            vec!["--format", "tar", "--tar-format", "v7"],
            "'--tar-format' takes pax, ustar or gnu, not 'v7'",
        ),
    ] {
        let output = create(&archive, &[&source], &args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(message), "{args:?}: {stderr}");
        assert!(!archive.exists());
    }
}

#[test]
fn hash_lists_the_digests_of_a_plain_tar_as_unconfirmed() {
    let fixture = Fixture::new();
    let source = sample(&fixture);
    let archive = fixture.0.join("notes.tar");
    success(create(&archive, &[&source], &["--json", "--format", "tar"]));
    // A plain TAR records no checksum of its data: every file's digest is
    // listed, and the exit code says nothing confirmed them.
    let output = cli("hash", &archive, &[]);
    assert_eq!(output.status.code(), Some(11));
    let list = String::from_utf8(output.stdout).unwrap();
    assert_eq!(list.lines().count(), 3, "{list}");
    assert!(
        list.contains("  Field Notes/Journal/monday.txt\n"),
        "{list}"
    );
    let notes = String::from_utf8(output.stderr).unwrap();
    assert!(
        notes.contains("unconfirmed: Field Notes/readings.csv"),
        "{notes}"
    );
    assert!(!notes.contains("not in the list"), "{notes}");
}

#[test]
fn a_read_limit_charges_a_tar_open_only_for_its_headers() {
    let fixture = Fixture::new();
    let root = fixture.0.join("data");
    fs::create_dir_all(&root).unwrap();
    // Varied bytes, so the 1 MiB file stays 1 MiB in the archive.
    let big: Vec<u8> = (0_u32..1024 * 1024)
        .map(|index| (index.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    fs::write(root.join("big.bin"), &big).unwrap();
    fs::write(root.join("small.txt"), b"small\n").unwrap();
    let archive = fixture.0.join("data.tar");
    success(create(&archive, &[&root], &["--json", "--format", "tar"]));
    let cap = (512 * 1024).to_string();
    // The open reads a few header blocks, not the whole file, so most of a
    // 512 KiB budget is left for the extraction of a small file.
    let small = id(&archive, "data/small.txt");
    let destination = fixture.0.join("small");
    let extracted = extract(
        &archive,
        &destination,
        &["--entry", &small, "--max-read-bytes", &cap],
    );
    assert!(
        extracted.status.success(),
        "{}",
        String::from_utf8_lossy(&extracted.stderr)
    );
    assert_eq!(
        fs::read(destination.join("data/small.txt")).unwrap(),
        b"small\n"
    );
    // The 1 MiB file does not fit what is left.
    let big_id = id(&archive, "data/big.bin");
    let limited = extract(
        &archive,
        &fixture.0.join("big"),
        &["--entry", &big_id, "--max-read-bytes", &cap],
    );
    let error = archive_failure(limited);
    assert_eq!(error["data"]["error"]["kind"], "limit_exceeded");
}

/// A compressed TAR opens as a TAR, with its stream as the alternative
/// `--open-as` names; inside another archive `--inner` opens it the same
/// way, and `--inner ID=gzip` gives the stream. `tar` names the TAR by its
/// format family.
#[test]
fn a_tar_gz_opens_as_a_tar_and_as_its_stream_on_request() {
    let fixture = Fixture::new();
    let source = sample(&fixture);
    let archive = fixture.0.join("notes.tar.gz");
    success(create(
        &archive,
        &[&source],
        &["--json", "--format", "tar.gz"],
    ));

    let info = success(cli("info", &archive, &["--json"]));
    let layer = &info["data"]["location"]["layers"][0];
    assert_eq!(layer["interpretation"]["id"], "tar-pax@0", "{info}");
    assert_eq!(layer["interpretation"]["confidence"], "payload");
    assert_eq!(layer["alternatives"][0]["id"], "gzip@0", "{info}");
    let text = cli("info", &archive, &[]);
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("Can also open as: gzip"), "{text}");
    // Each save compresses the whole TAR again, so the desktop app does
    // not offer to save after every edit (#102).
    assert_eq!(info["data"]["direct_mode"]["available"], false, "{info}");
    assert!(
        text.contains(
            "Direct Mode: not available: The archive is a TAR compressed with gzip, so each save would compress all of it again.\n"
        ),
        "{text}"
    );

    let stream = success(cli("list", &archive, &["--json", "--open-as", "gzip"]));
    let entries = stream["data"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{stream}");
    assert_eq!(entries[0]["name"]["display"], "notes.tar");
    // The format family names the TAR, whichever variant it is.
    for choice in ["tar", "TAR", "tar-pax@0"] {
        let tar = success(cli("info", &archive, &["--json", "--open-as", choice]));
        assert_eq!(tar["data"]["capabilities"]["id"], "tar-pax", "{choice}");
    }
    // A family the file does not hold lists the ways to read it.
    let output = cli("list", &archive, &["--json", "--open-as", "zip"]);
    assert_eq!(output.status.code(), Some(16));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    let offered: Vec<_> = value["data"]["open_failure"]["interpretations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|interpretation| interpretation["id"].as_str().unwrap())
        .collect();
    assert_eq!(offered, ["gzip@0", "tar-pax@0"]);

    let outer = fixture.0.join("outer.zip");
    success(create(
        &outer,
        &[&archive],
        &["--json", "--compression", "stored"],
    ));
    let inner = id(&outer, "notes.tar.gz");
    let nested = success(cli("list", &outer, &["--json", "--inner", &inner]));
    let names: Vec<_> = nested["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"]["display"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"Field Notes/readings.csv"), "{names:?}");
    let choice = format!("{inner}=gzip");
    let stream = success(cli("list", &outer, &["--json", "--inner", &choice]));
    assert_eq!(stream["data"]["entries"].as_array().unwrap().len(), 1);
    let choice = format!("{inner}=tar");
    let tar = success(cli("info", &outer, &["--json", "--inner", &choice]));
    assert_eq!(tar["data"]["capabilities"]["id"], "tar-pax");
}

/// A TAR in two gzip members: the dry run lists the change a save makes to
/// the stream, in its text and its JSON.
#[test]
fn the_dry_run_lists_what_a_save_changes_in_the_stream() {
    let fixture = Fixture::new();
    let source = sample(&fixture);
    let tar = fixture.0.join("notes.tar");
    success(create(&tar, &[&source], &["--json", "--format", "tar"]));
    let bytes = fs::read(&tar).unwrap();
    let mut joined = Vec::new();
    for (index, part) in [&bytes[..1024], &bytes[1024..]].into_iter().enumerate() {
        let input = fixture.0.join(format!("part{index}"));
        fs::write(&input, part).unwrap();
        let output = fixture.0.join(format!("part{index}.gz"));
        success(create(&output, &[&input], &["--json", "--format", "gzip"]));
        joined.extend(fs::read(&output).unwrap());
    }
    let archive = fixture.0.join("two.tar.gz");
    fs::write(&archive, &joined).unwrap();
    let saved = fixture.0.join("saved.tar.gz");
    let entry = id(&archive, "Field Notes/readings.csv");
    let args = [
        "--entry",
        entry.as_str(),
        "--name",
        "depths.csv",
        "--output",
        saved.to_str().unwrap(),
        "--dry-run",
    ];
    let review = cli("rename", &archive, &args);
    assert!(review.status.success());
    let review = String::from_utf8(review.stdout).unwrap();
    assert!(
        review.contains(
            "Compressed stream · gzip, level 6\n  Keeps · operating system 255, extra flags 0\n  Changes · The 2 gzip members become one, and the headers after the first are not kept.\n"
        ),
        "{review}"
    );
    let mut json = args.to_vec();
    json.push("--json");
    let review = success(cli("rename", &archive, &json));
    assert_eq!(
        review["data"]["stream"]["changes"][0]["property"],
        "members"
    );
    assert!(!saved.exists());
}

/// A TAR made by macOS tar (#494) carries `._name` AppleDouble members
/// beside its items and `._.` for its own folder. Extraction succeeds, no
/// member is written as a file, and the dry run, the report text and the
/// JSON name each one. On macOS they are applied as metadata; other
/// systems leave them out.
#[test]
fn a_tar_from_macos_tar_extracts_with_its_apple_double_members_reported() {
    let fixture = Fixture::new();
    let archive = fixture.0.join("macos.tar.gz");
    fs::write(
        &archive,
        fixture_bytes(include_str!(
            "../../../../tests/fixtures/bsdtar-3.5.3-macos-appledouble.hex"
        )),
    )
    .unwrap();
    let destination = fixture.0.join("out");
    let applied = cfg!(target_os = "macos");

    let preview = success(extract(&archive, &destination, &["--dry-run"]));
    assert!(!destination.exists());
    let planned = preview["data"]["apple_double"].as_array().unwrap();
    assert_eq!(planned.len(), 5);
    assert_eq!(planned[0]["path"], "._.");
    assert_eq!(planned[0]["describes"], "");
    for item in planned {
        assert_eq!(
            item["action"],
            if applied { "apply" } else { "skip" },
            "{item}"
        );
    }
    let text = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["extract", "--dry-run", "--output"])
        .arg(&destination)
        .arg("--")
        .arg(&archive)
        .output()
        .unwrap();
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    let expected = if applied {
        "macOS metadata Notes/._a.txt: apply to Notes/a.txt\n"
    } else {
        "macOS metadata Notes/._a.txt: leave out (Leave Out is chosen for macOS metadata)\n"
    };
    assert!(text.contains(expected), "{text}");

    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["extract", "--output"])
        .arg(&destination)
        .arg("--")
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    let expected = if applied {
        "macOS metadata Notes/._a.txt: applied com.example.note, com.apple.FinderInfo to Notes/a.txt; not applied: com.apple.provenance (the system manages it)\n"
    } else {
        "macOS metadata Notes/._a.txt: left out (Leave Out is chosen for macOS metadata)\n"
    };
    assert!(text.contains(expected), "{text}");
    let mut written = Vec::new();
    for item in fs::read_dir(destination.join("Notes")).unwrap() {
        written.push(item.unwrap().file_name().to_string_lossy().into_owned());
    }
    written.sort();
    assert_eq!(written, ["a.txt", "b.txt", "c.txt"]);
    assert_eq!(
        fs::read(destination.join("Notes/a.txt")).unwrap(),
        b"alpha\n"
    );
    #[cfg(target_os = "macos")]
    {
        let mut value = [0; 64];
        let length = rustix::fs::getxattr(
            destination.join("Notes/a.txt"),
            "com.example.note",
            &mut value[..],
        )
        .unwrap();
        assert_eq!(&value[..length], b"tagged by test");
        let length =
            rustix::fs::getxattr(&destination, "com.example.root", &mut value[..]).unwrap();
        assert_eq!(&value[..length], b"root attr");
    }

    let again = fixture.0.join("again");
    let report = success(extract(&archive, &again, &[]));
    let outcomes = report["data"]["report"]["apple_double"].as_array().unwrap();
    assert_eq!(outcomes.len(), 5);
    let a = outcomes
        .iter()
        .find(|outcome| outcome["path"] == "Notes/._a.txt")
        .unwrap();
    assert_eq!(a["describes"], "Notes/a.txt");
    if applied {
        assert_eq!(a["result"], "applied");
        assert_eq!(
            a["applied"],
            json!(["com.example.note", "com.apple.FinderInfo"])
        );
    } else {
        assert_eq!(a["result"], "skipped");
        assert_eq!(a["reason"], "left_out");
    }
}

/// `--apple-double` chooses what happens to those members (#494): keep
/// writes each as an ordinary file with its bytes on every system, skip
/// leaves them out, and apply, the default on macOS, is a usage error
/// elsewhere.
#[test]
fn apple_double_keeps_leaves_out_or_applies_the_members() {
    let fixture = Fixture::new();
    let archive = fixture.0.join("macos.tar.gz");
    fs::write(
        &archive,
        fixture_bytes(include_str!(
            "../../../../tests/fixtures/bsdtar-3.5.3-macos-appledouble.hex"
        )),
    )
    .unwrap();
    let member = |items: &[Value], path: &str| {
        items
            .iter()
            .find(|item| item["path"] == path)
            .unwrap_or_else(|| panic!("{path} is named"))
            .clone()
    };

    let kept = fixture.0.join("kept");
    let preview = success(extract(
        &archive,
        &kept,
        &["--dry-run", "--apple-double", "keep"],
    ));
    let planned = preview["data"]["apple_double"].as_array().unwrap();
    let root = member(planned, "._.");
    assert_eq!(root["action"], "skip");
    assert_eq!(root["reason"], "trailing_dot");
    let a = member(planned, "Notes/._a.txt");
    assert_eq!(a["action"], "keep");
    assert_eq!(a["written"], "Notes/._a.txt");
    assert!(!kept.exists());

    let report = success(extract(&archive, &kept, &["--apple-double", "keep"]));
    let outcomes = report["data"]["report"]["apple_double"].as_array().unwrap();
    assert_eq!(outcomes.len(), 5);
    let a = member(outcomes, "Notes/._a.txt");
    assert_eq!(a["result"], "kept");
    assert_eq!(a["written"], "Notes/._a.txt");
    assert_eq!(member(outcomes, "._.")["reason"], "trailing_dot");
    let mut written: Vec<String> = fs::read_dir(kept.join("Notes"))
        .unwrap()
        .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    written.sort();
    assert_eq!(
        written,
        ["._a.txt", "._b.txt", "._c.txt", "a.txt", "b.txt", "c.txt"]
    );
    assert!(kept.join("._Notes").is_file());
    let listed = success(cli("list", &archive, &["--json"]));
    let size = listed["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"]["display"] == "Notes/._a.txt")
        .unwrap()["size"]
        .as_u64()
        .unwrap();
    let bytes = fs::read(kept.join("Notes/._a.txt")).unwrap();
    assert_eq!(bytes.len() as u64, size);
    assert_eq!(bytes[..8], [0x00, 0x05, 0x16, 0x07, 0x00, 0x02, 0x00, 0x00]);
    assert!(bytes.windows(14).any(|window| window == b"tagged by test"));
    #[cfg(target_os = "macos")]
    assert!(
        rustix::fs::getxattr(
            kept.join("Notes/a.txt"),
            "com.example.note",
            &mut [0; 64][..]
        )
        .is_err()
    );
    let text = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["extract", "--apple-double", "keep", "--output"])
        .arg(fixture.0.join("kept text"))
        .arg("--")
        .arg(&archive)
        .output()
        .unwrap();
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(
        text.contains("macOS metadata Notes/._a.txt: kept as file Notes/._a.txt\n"),
        "{text}"
    );
    assert!(
        text.contains(
            "macOS metadata ._.: left out (a name that ends in a dot cannot be written)\n"
        ),
        "{text}"
    );

    let left_out = fixture.0.join("left out");
    let report = success(extract(&archive, &left_out, &["--apple-double", "skip"]));
    for outcome in report["data"]["report"]["apple_double"].as_array().unwrap() {
        assert_eq!(outcome["result"], "skipped", "{outcome}");
        assert_eq!(outcome["reason"], "left_out", "{outcome}");
    }
    assert!(!left_out.join("Notes/._a.txt").exists());
    assert!(!left_out.join("._Notes").exists());

    let applied = fixture.0.join("applied");
    let output = extract(&archive, &applied, &["--apple-double", "apply"]);
    if cfg!(target_os = "macos") {
        let report = success(output);
        let outcomes = report["data"]["report"]["apple_double"].as_array().unwrap();
        assert_eq!(member(outcomes, "Notes/._a.txt")["result"], "applied");
    } else {
        assert_eq!(output.status.code(), Some(2));
        let message = String::from_utf8(output.stderr).unwrap();
        assert!(
            message.contains(
                "'--apple-double apply' needs macOS, which stores this metadata. Use keep or skip"
            ),
            "{message}"
        );
        assert!(!applied.exists());
    }

    let unknown = extract(
        &archive,
        &fixture.0.join("unknown"),
        &["--apple-double", "maybe"],
    );
    assert_eq!(unknown.status.code(), Some(2));
    // apply is offered only where it works.
    let values = if cfg!(target_os = "macos") {
        "apply, keep or skip"
    } else {
        "keep or skip"
    };
    assert!(
        String::from_utf8_lossy(&unknown.stderr)
            .contains(&format!("'--apple-double' takes {values}, not 'maybe'"))
    );
    let elsewhere = cli("list", &archive, &["--apple-double", "keep"]);
    assert_eq!(elsewhere.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&elsewhere.stderr)
            .contains("unknown option '--apple-double' for 'list'")
    );
    let help = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["extract", "--help"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&help.stdout).contains("--apple-double <choice>"));
}

/// A link is stored as a link in a new TAR or ZIP, and one that leads out
/// of the archive is named in a warning before and after the save.
#[cfg(unix)]
#[test]
fn create_stores_links_and_warns_about_one_that_leads_out() {
    let fixture = Fixture::new();
    let source = sample(&fixture);
    std::os::unix::fs::symlink("readings.csv", source.join("latest.csv")).unwrap();
    std::os::unix::fs::symlink("/etc/hosts", source.join("hosts")).unwrap();
    // The warning quotes a target once: a quote and a format character in
    // it are escaped, and the text is not escaped again.
    std::os::unix::fs::symlink("/tmp/say \"hi\"\u{202e}", source.join("quoted")).unwrap();
    let warning = "\"Field Notes/hosts\" is a link to the absolute path \"/etc/hosts\". It is \
                   stored as it is, as tar stores it, so the archive shows a path of this \
                   computer. ArcForge's extraction does not create it as a link; other tools \
                   may, and it then points to that path on their system.";
    let quoted = "\"Field Notes/quoted\" is a link to the absolute path \
                  \"/tmp/say \\\"hi\\\"\\u{202e}\". It is stored as it is, as tar stores it, \
                  so the archive shows a path of this computer. ArcForge's extraction does \
                  not create it as a link; other tools may, and it then points to that path \
                  on their system.";
    for (name, format) in [("links.tar.gz", "tar.gz"), ("links.zip", "zip")] {
        let archive = fixture.0.join(name);
        let args = ["--json", "--format", format];
        let plan = success(create(
            &archive,
            &[&source],
            &[&args[..], &["--dry-run"]].concat(),
        ));
        assert_eq!(
            plan["data"]["warnings"],
            json!([warning, quoted]),
            "{format}"
        );
        let items = plan["data"]["plan"]["items"].as_array().unwrap();
        let hosts = items
            .iter()
            .find(|item| item["path"] == "Field Notes/hosts")
            .unwrap();
        assert_eq!(hosts["action"], "add");
        assert_eq!(
            hosts["link"],
            json!({"target": "/etc/hosts", "warning": "absolute"})
        );
        let text = create(&archive, &[&source], &["--format", format, "--dry-run"]);
        let text = String::from_utf8(text.stdout).unwrap();
        assert!(text.contains("link to /etc/hosts"), "{text}");
        assert!(text.contains(&format!("Warning: {warning}\n")), "{text}");
        assert!(text.contains(&format!("Warning: {quoted}\n")), "{text}");
        assert!(!archive.exists());

        let created = success(create(&archive, &[&source], &args));
        assert_eq!(
            created["data"]["warnings"],
            json!([warning, quoted]),
            "{format}"
        );
        let report = &created["data"]["report"];
        assert_eq!(
            (&report["files"], &report["links"], &report["folders"]),
            (&json!(3), &json!(3), &json!(2)),
            "{format}"
        );
        // The text counts the links apart from the files too.
        let again = fixture.0.join(format!("text-{name}"));
        let text = create(&again, &[&source], &["--format", format]);
        assert!(text.status.success());
        let text = String::from_utf8(text.stdout).unwrap();
        assert!(
            text.contains(" with 3 files, 3 links and 2 folders"),
            "{text}"
        );
        assert!(text.contains(&format!("Warning: {quoted}\n")), "{text}");
        let listed = success(cli("list", &archive, &["--json"]));
        let entries = listed["data"]["entries"].as_array().unwrap();
        for (path, kind) in [
            ("Field Notes/hosts", "symlink"),
            ("Field Notes/latest.csv", "symlink"),
        ] {
            let entry = entries
                .iter()
                .find(|entry| entry["name"]["display"] == path)
                .unwrap_or_else(|| panic!("{format}: {path} is listed"));
            assert_eq!(entry["kind"], kind, "{format}: {path}");
        }
    }
    // A 7z leaves the links out and says why.
    let archive = fixture.0.join("links.7z");
    let plan = success(create(
        &archive,
        &[&source],
        &["--json", "--format", "7z", "--dry-run"],
    ));
    assert_eq!(plan["data"]["warnings"], json!([]));
    let items = plan["data"]["plan"]["items"].as_array().unwrap();
    let hosts = items
        .iter()
        .find(|item| item["path"] == "Field Notes/hosts")
        .unwrap();
    assert_eq!(hosts["action"], "skip");
    assert_eq!(hosts["reason"]["kind"], "link");
}

/// `extract --verbose` with the streamed note on standard error, and the
/// report on standard output.
fn extract_noting(archive: &Path, destination: &Path, args: &[&str]) -> (Value, String) {
    let output = extract(archive, destination, &[&["--verbose"], args].concat());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        serde_json::from_slice(&output.stdout).expect("structured success"),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn a_whole_tar_into_a_new_folder_is_extracted_as_it_is_read() {
    let fixture = Fixture::new();
    let source = sample(&fixture);
    let archive = fixture.0.join("notes.tar.gz");
    success(create(
        &archive,
        &[&source],
        &["--json", "--format", "tar.gz"],
    ));
    let revision = success(cli("info", &archive, &["--json"]))["data"]["metadata_revision"].clone();

    let streamed = fixture.0.join("streamed");
    let (report, notes) = extract_noting(&archive, &streamed, &[]);
    assert!(notes.contains("as it was read"), "{notes}");
    assert_eq!(report["data"]["metadata_revision"], revision);
    assert_eq!(report["data"]["report"]["files_written"], 3);
    assert_eq!(
        fs::read(streamed.join("Field Notes/Journal/tuesday.txt")).unwrap(),
        b"wind from the west\n"
    );

    // A selection, a filter or a review needs the opened archive; the tree
    // is the same.
    let opened = fixture.0.join("opened");
    let (_, notes) = extract_noting(&archive, &opened, &["--include", "**"]);
    assert!(!notes.contains("as it was read"), "{notes}");
    for name in [
        "Field Notes/readings.csv",
        "Field Notes/Journal/monday.txt",
        "Field Notes/Journal/tuesday.txt",
    ] {
        assert_eq!(
            fs::read(streamed.join(name)).unwrap(),
            fs::read(opened.join(name)).unwrap()
        );
    }

    // An existing destination is refused as before, with nothing written.
    let refused = archive_failure(extract(&archive, &streamed, &[]));
    assert_eq!(
        refused["data"]["error"]["kind"], "destination_exists",
        "{refused}"
    );
}

#[test]
fn a_streamed_tar_stops_at_a_name_that_needs_an_encoding() {
    let fixture = Fixture::new();
    let first = fixture.0.join("first.txt");
    fs::write(&first, b"first\n").unwrap();
    // A TAR of "first.txt" and then a Latin-1 name, written by hand: one
    // header block, the data block, and two zero blocks at the end.
    let mut tar = Vec::new();
    for (name, data) in [
        (&b"first.txt"[..], &b"first\n"[..]),
        (b"caf\xe9.txt", b"cafe\n"),
    ] {
        let mut header = [0_u8; 512];
        header[..name.len()].copy_from_slice(name);
        header[100..107].copy_from_slice(b"0000644");
        header[108..115].copy_from_slice(b"0000000");
        header[116..123].copy_from_slice(b"0000000");
        header[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
        header[136..147].copy_from_slice(b"14500000000");
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        header[148..156].copy_from_slice(b"        ");
        let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
        header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        tar.extend_from_slice(&header);
        let mut block = [0_u8; 512];
        block[..data.len()].copy_from_slice(data);
        tar.extend_from_slice(&block);
    }
    tar.extend_from_slice(&[0; 1024]);
    let archive = fixture.0.join("names.tar");
    fs::write(&archive, &tar).unwrap();

    let output = fixture.0.join("out");
    let refused = archive_failure(extract(&archive, &output, &[]));
    let data = &refused["data"];
    assert_eq!(
        data["error"]["kind"], "filename_encoding_required",
        "{refused}"
    );
    assert_eq!(
        data["filename_resolution"]["affected_entry_ids"],
        serde_json::json!([1])
    );
    let revision = success(cli("info", &archive, &["--json"]))["data"]["metadata_revision"].clone();
    assert_eq!(data["metadata_revision"], revision);
    // What came before the name is written and reported, with the folder
    // that holds it.
    assert_eq!(
        data["extraction"]["completed_entries"],
        serde_json::json!([0])
    );
    assert_eq!(fs::read(output.join("first.txt")).unwrap(), b"first\n");
    assert_eq!(
        data["retained_output"], data["extraction"]["destination"],
        "{refused}"
    );
    assert!(
        Path::new(data["retained_output"].as_str().unwrap()).ends_with("out"),
        "{refused}"
    );

    // A person is told where it is and what a retry needs.
    let told = fixture.0.join("told");
    let text = Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("extract")
        .arg("--output")
        .arg(&told)
        .arg("--")
        .arg(&archive)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap();
    assert_eq!(text.status.code(), Some(4));
    let stderr = String::from_utf8_lossy(&text.stderr);
    // Text output escapes a backslash, so a Windows path shows doubled ones.
    let shown = told.display().to_string().replace('\\', "\\\\");
    assert!(
        stderr.contains(&format!(
            "The entries before that name were extracted into {shown}, which stays. Remove that folder or choose another --output, then run the command again with the choice."
        )),
        "{stderr}"
    );

    // The retry as the refusal describes it: the same command with the
    // choice, once the folder is removed, or with another --output.
    let choice = [
        "--entry-encoding",
        "1=windows-1252",
        "--metadata-revision",
        revision.as_str().unwrap(),
    ];
    fs::remove_dir_all(&output).unwrap();
    success(extract(&archive, &output, &choice));
    assert_eq!(fs::read(output.join("first.txt")).unwrap(), b"first\n");
    assert_eq!(fs::read(output.join("café.txt")).unwrap(), b"cafe\n");
    let chosen = fixture.0.join("chosen");
    success(extract(&archive, &chosen, &choice));
    assert_eq!(fs::read(chosen.join("café.txt")).unwrap(), b"cafe\n");
}

#[test]
fn a_tar_cut_inside_its_first_member_is_opened_as_usual() {
    let fixture = Fixture::new();
    // A TAR of one file of 100,000 bytes, cut inside its data.
    let mut header = [0_u8; 512];
    header[..9].copy_from_slice(b"first.bin");
    header[100..107].copy_from_slice(b"0000644");
    header[108..115].copy_from_slice(b"0000000");
    header[116..123].copy_from_slice(b"0000000");
    header[124..135].copy_from_slice(format!("{:011o}", 100_000).as_bytes());
    header[136..147].copy_from_slice(b"14500000000");
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
    header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    let mut tar = header.to_vec();
    tar.extend(std::iter::repeat_n(7_u8, 50_000));
    let archive = fixture.0.join("cut.tar");
    fs::write(&archive, &tar).unwrap();
    let output = fixture.0.join("out");
    let refused = extract(&archive, &output, &[]);
    // The open's own diagnosis, with nothing written.
    let opened = cli("info", &archive, &["--json"]);
    assert_eq!(refused.status.code(), opened.status.code());
    assert_ne!(refused.status.code(), Some(0));
    assert!(!output.exists());
}
