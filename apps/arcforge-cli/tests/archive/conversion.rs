use super::*;

fn review(source: &Path, destination: &Path, flags: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_afc"));
    command
        .args([
            "convert",
            "--dry-run",
            "--json",
            "--format",
            "7z",
            "--output",
        ])
        .arg(destination)
        .args(flags)
        .arg("--")
        .arg(source)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap()
}

#[test]
fn conversion_review_reports_comment_loss_before_creating_an_archive() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let bytes = fs::read(&source).unwrap();
    let destination = fixture.0.join("converted.7z");

    let response = success(review(&source, &destination, &[]));
    assert_eq!(response["kind"], "conversion_review");
    let plan = &response["data"];
    assert_eq!(plan["source"]["format"], "zip");
    assert_eq!(plan["destination"]["format"], "7z");
    assert_eq!(plan["blocked_by"], json!(["comments"]));
    assert_eq!(plan["entries"][0]["entry_id"], 0);
    assert_eq!(plan["entries"][0]["path"], "hello.txt");

    let response = success(review(&source, &destination, &["--allow-comment-loss"]));
    assert_eq!(response["data"]["blocked_by"], json!([]));
    let comments = response["data"]["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|effect| effect["feature"] == "comments")
        .unwrap();
    assert_eq!(comments["action"], "drop");
    assert!(!destination.exists());
    assert_eq!(fs::read(source).unwrap(), bytes);
}

#[test]
fn conversion_review_refuses_an_existing_destination_even_with_loss_approval() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let destination = fixture.0.join("converted.7z");
    fs::write(&destination, b"other user's output").unwrap();
    let error = archive_failure(review(&source, &destination, &["--allow-comment-loss"]));
    assert_eq!(error["data"]["error"]["kind"], "destination_exists");
    assert_eq!(fs::read(destination).unwrap(), b"other user's output");
}

#[test]
fn encrypted_zip_review_requires_explicit_decryption_consent() {
    let fixture = Fixture::new();
    let source = super::zip_passwords::archive(&fixture, "7zip-aes256.zip");
    let destination = fixture.0.join("converted.7z");

    let response = success(review(&source, &destination, &[]));
    assert_eq!(response["data"]["source"]["encrypted_contents"], true);
    assert_eq!(response["data"]["blocked_by"], json!(["encryption"]));
    let response = success(review(&source, &destination, &["--allow-encryption-loss"]));
    assert_eq!(response["data"]["blocked_by"], json!([]));
    assert!(!destination.exists());
}

#[test]
fn a_conversion_keeps_names_that_differ_only_in_case() {
    let fixture = Fixture::new();
    let one = fixture.0.join("One.txt");
    let two = fixture.0.join("Two.txt");
    fs::write(&one, b"first").unwrap();
    fs::write(&two, b"second").unwrap();
    let source = fixture.0.join("collision.zip");
    let created = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["create", "--json"])
        .arg("--")
        .arg(&source)
        .arg(&one)
        .arg(&two)
        .output()
        .unwrap();
    success(created);
    let mut bytes = fs::read(&source).unwrap();
    let offsets: Vec<_> = bytes
        .windows(b"Two.txt".len())
        .enumerate()
        .filter_map(|(offset, window)| (window == b"Two.txt").then_some(offset))
        .collect();
    assert_eq!(offsets.len(), 2);
    for offset in offsets {
        bytes[offset..offset + b"one.txt".len()].copy_from_slice(b"one.txt");
    }
    fs::write(&source, bytes).unwrap();
    let destination = fixture.0.join("converted.7z");
    let response = success(review(&source, &destination, &[]));
    let plan = &response["data"];
    assert_eq!(plan["entries"][0]["path"], "One.txt");
    assert_eq!(plan["entries"][1]["path"], "one.txt");
    assert_eq!(plan["changed_names"], Value::Null);
    success(convert(&source, &destination, "7z", &[]));
    assert!(destination.is_file());
}

#[test]
fn a_conversion_numbers_the_second_entry_with_one_path() {
    let fixture = Fixture::adapter_inventory();
    let source = fixture.path();
    let destination = fixture.0.join("converted.7z");
    let flags = ["--allow-comment-loss"];
    let response = success(review(&source, &destination, &flags));
    assert_eq!(
        response["data"]["changed_names"],
        json!([{
            "entry_id": 1,
            "path": "same.txt",
            "written": "same (1).txt",
            "directory": false,
            "problem": "taken",
        }])
    );
    let converted = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["convert", "--format", "7z", "--output"])
        .arg(&destination)
        .args(flags)
        .arg("--")
        .arg(&source)
        .output()
        .unwrap();
    assert!(converted.status.success());
    let text = String::from_utf8(converted.stdout).unwrap();
    assert!(
        text.contains("New name: same.txt as same (1).txt (another item has this name)\n"),
        "{text}"
    );
}

#[test]
fn conversion_review_obeys_the_decoded_entry_budget() {
    let fixture = Fixture::new();
    let destination = fixture.0.join("converted.7z");
    let error = archive_failure(review(
        &fixture.path(),
        &destination,
        &["--max-entry-bytes", "1"],
    ));
    assert_eq!(error["data"]["error"]["kind"], "limit_exceeded");
    assert!(!destination.exists());
}

#[test]
fn gzip_review_reports_header_comment_and_unknown_decoded_size() {
    use std::io::Write as _;

    let fixture = Fixture::new();
    let source = fixture.0.join("sample.txt.gz");
    let mut gzip = flate2::GzBuilder::new()
        .comment("A comment in the original Gzip header")
        .write(
            fs::File::create(&source).unwrap(),
            flate2::Compression::fast(),
        );
    gzip.write_all(b"Nonempty stream.\n").unwrap();
    gzip.finish().unwrap();
    let destination = fixture.0.join("converted.7z");

    let response = success(review(&source, &destination, &[]));
    let plan = &response["data"];
    assert_eq!(plan["source"]["format"], "gzip");
    assert_eq!(plan["blocked_by"], json!(["comments"]));
    assert!(plan["entries"][0]["size"].is_null());
    assert!(plan["total_bytes"].is_null());
    assert!(!destination.exists());
}

#[test]
fn conversion_review_reports_unresolved_legacy_names_before_output() {
    let fixture = Fixture::name_evidence();
    let destination = fixture.0.join("converted.7z");

    let response = archive_failure(review(&fixture.path(), &destination, &[]));
    assert_eq!(
        response["data"]["error"]["kind"],
        "filename_encoding_required"
    );
    assert!(!destination.exists());
}

#[cfg(unix)]
#[test]
fn conversion_review_refuses_a_dangling_destination_link() {
    let fixture = Fixture::new();
    let destination = fixture.0.join("converted.7z");
    let missing = fixture.0.join("missing");
    std::os::unix::fs::symlink(&missing, &destination).unwrap();

    let response = archive_failure(review(&fixture.path(), &destination, &[]));
    assert_eq!(response["data"]["error"]["kind"], "destination_exists");
    assert_eq!(fs::read_link(destination).unwrap(), missing);
}

fn convert(source: &Path, destination: &Path, format: &str, flags: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["convert", "--json", "--format", format, "--output"])
        .arg(destination)
        .args(flags)
        .arg("--")
        .arg(source)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap()
}

#[test]
fn conversion_publishes_verified_archives_in_two_other_formats() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let original = fs::read(&source).unwrap();

    for (extension, format) in [("7z", "7z"), ("tar", "tar-pax")] {
        let destination = fixture.0.join(format!("converted.{extension}"));
        let denied = convert(&source, &destination, extension, &[]);
        assert!(!denied.status.success());
        assert!(!destination.exists());

        let result = success(convert(
            &source,
            &destination,
            extension,
            &["--allow-comment-loss"],
        ));
        assert_eq!(result["kind"], "conversion");
        assert_eq!(result["data"]["destination"]["format"], format);
        assert_eq!(result["data"]["written"]["files"], 2);

        let before = fixture.0.join(format!("source-for-{extension}"));
        let after = fixture.0.join(format!("readback-{extension}"));
        success(extract(&source, &before, &[]));
        success(extract(&destination, &after, &[]));
        for name in ["hello.txt", "folder/Привет.txt"] {
            assert_eq!(
                fs::read(before.join(name)).unwrap(),
                fs::read(after.join(name)).unwrap()
            );
        }
        assert_eq!(fs::read(&source).unwrap(), original);
    }
}

#[test]
fn encrypted_conversion_needs_consent_and_the_source_password() {
    let fixture = Fixture::new();
    let source = super::zip_passwords::archive(&fixture, "7zip-aes256.zip");
    let original = fs::read(&source).unwrap();
    let destination = fixture.0.join("decrypted.tar");
    let refused = convert(&source, &destination, "tar", &[]);
    assert!(
        !refused.status.success(),
        "conversion without consent succeeded"
    );
    assert!(!destination.exists());

    let needs_password = convert(&source, &destination, "tar", &["--allow-encryption-loss"]);
    assert_eq!(needs_password.status.code(), Some(15));
    assert!(!destination.exists());

    let arguments: &[&std::ffi::OsStr] = &[
        "convert".as_ref(),
        "--json".as_ref(),
        "--format".as_ref(),
        "tar".as_ref(),
        "--output".as_ref(),
        destination.as_os_str(),
        "--allow-encryption-loss".as_ref(),
        "--password-stdin".as_ref(),
        "--".as_ref(),
        source.as_os_str(),
    ];
    let wrong = super::passwords::with_stdin(arguments, b"wrong-password\n");
    assert!(!wrong.status.success(), "wrong password accepted");
    assert!(!destination.exists());
    let converted = super::passwords::with_stdin(arguments, b"arcforge-77\n");
    assert!(
        converted.status.success(),
        "password-protected conversion failed"
    );
    let report: Value = serde_json::from_slice(&converted.stdout).unwrap();
    assert_eq!(report["data"]["source"]["encrypted_contents"], true);
    assert_eq!(report["data"]["blocked_by"], json!([]));
    let before = fixture.0.join("original-contents");
    let after = fixture.0.join("converted-contents");
    let before_text = before.to_str().unwrap();
    let extracted = super::passwords::archive_command(
        "extract",
        &source,
        &["--json", "--password-stdin", "--output", before_text],
        "arcforge-77\n",
    );
    assert!(
        extracted.status.success(),
        "encrypted source comparison failed"
    );
    success(extract(&destination, &after, &[]));
    let members = fs::read_dir(&before)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(!members.is_empty());
    assert_eq!(fs::read_dir(&after).unwrap().count(), members.len());
    for member in members {
        assert!(
            fs::read(member.path()).unwrap() == fs::read(after.join(member.file_name())).unwrap(),
            "decrypted content changed"
        );
    }
    assert!(fs::read(&source).unwrap() == original, "source changed");
}

#[test]
fn conversion_refuses_a_readable_tar_with_its_end_cut_off() {
    let fixture = Fixture::new();
    let note = fixture.0.join("note.txt");
    fs::write(&note, b"visible before the damage").unwrap();
    let source = fixture.0.join("cut.tar");
    success(
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["create", "--json", "--format", "tar"])
            .arg("--")
            .arg(&source)
            .arg(&note)
            .output()
            .unwrap(),
    );
    let mut original = fs::read(&source).unwrap();
    assert!(
        original[original.len() - 1024..]
            .iter()
            .all(|&byte| byte == 0)
    );
    // A TAR writer may pad beyond the two zero blocks. Keep just the
    // complete blocks up to and including the last nonzero payload byte.
    let payload_end = original.iter().rposition(|&byte| byte != 0).unwrap();
    original.truncate((payload_end / 512 + 1) * 512);
    fs::write(&source, &original).unwrap();
    let listed = super::passwords::archive_command("list", &source, &["--json"], "");
    assert!(listed.status.success(), "readable prefix was not listed");
    let destination = fixture.0.join("cut.7z");

    for result in [
        review(&source, &destination, &[]),
        convert(&source, &destination, "7z", &[]),
    ] {
        assert!(!result.status.success());
        assert!(!destination.exists());
    }
    assert_eq!(fs::read(source).unwrap(), original);
}

/// A TAR of Linux software has links (#1158).
#[cfg(unix)]
#[test]
fn a_conversion_with_links_names_what_is_left_out_and_ends_with_11() {
    let fixture = Fixture::new();
    let root = fixture.0.join("in");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("lib.so.1"), b"library").unwrap();
    std::os::unix::fs::symlink("lib.so.1", root.join("lib.so")).unwrap();
    let afc = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(args)
            .current_dir(&fixture.0)
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (
            output.status.code(),
            text(output.stdout),
            text(output.stderr),
        )
    };
    assert_eq!(afc(&["create", "a.tar", "in"]).0, Some(0));

    let (code, text, error) = afc(&["convert", "a.tar", "-o", "a.zip"]);
    assert_eq!(code, Some(0), "{error}");
    assert!(
        text.contains("with 1 files, 1 links and 1 folders"),
        "{text}"
    );

    let line = "Skipped: in/lib.so (is a link; ArcForge stores links only when it creates a ZIP or TAR archive)";
    let (code, text, _) = afc(&["convert", "a.tar", "-o", "a.7z", "--dry-run"]);
    assert_eq!(code, Some(0));
    assert!(text.contains(line), "{text}");
    let (code, text, error) = afc(&["convert", "a.tar", "-o", "a.7z"]);
    assert_eq!(code, Some(11), "{error}");
    assert!(text.contains(line), "{text}");
    assert!(
        text.contains("The archive was created without 1 item."),
        "{text}"
    );

    let (code, text, error) = afc(&["convert", "a.tar", "-o", "b.7z", "--follow-links", "--json"]);
    assert_eq!(code, Some(0), "{error}");
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(document["data"]["written"]["files"], 2);
    let (code, text, error) = afc(&["convert", "a.tar", "-o", "c.7z", "--json"]);
    assert_eq!(code, Some(11), "{error}");
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(document["data"]["left_out"][0]["path"], "in/lib.so");
}
