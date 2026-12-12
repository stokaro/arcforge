use super::*;

fn review(source: &Path, destination: &Path, flags: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"));
    command
        .args(["convert", "--dry-run", "--json", "--to", "7z", "--output"])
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
fn conversion_review_reports_both_ids_when_portable_names_collide() {
    let fixture = Fixture::new();
    let one = fixture.0.join("One.txt");
    let two = fixture.0.join("Two.txt");
    fs::write(&one, b"first").unwrap();
    fs::write(&two, b"second").unwrap();
    let source = fixture.0.join("collision.zip");
    let created = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .args(["create", "--json", "--output"])
        .arg(&source)
        .arg("--")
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
    let response = archive_failure(review(&source, &destination, &[]));
    assert_eq!(response["data"]["error"]["kind"], "path_collision");
    assert_eq!(
        response["data"]["error"]["detail"]["entries"],
        json!([0, 1])
    );
    assert!(!destination.exists());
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
