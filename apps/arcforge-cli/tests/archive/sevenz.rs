//! The 7-Zip 26.06 reference writer produced these archives. The CLI has no
//! access to the writer while running the test.

use super::*;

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
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn archived_links_are_refused_before_any_destination_is_created() {
    let fixture = Fixture::new();
    let path = fixture.0.join("with-link.7z");
    let original = fixture_bytes(include_str!(
        "../../../../tests/fixtures/7zip-26.06-links.hex"
    ));
    fs::write(&path, &original).unwrap();
    let listing = success(cli("list", &path, &["--json", "--container"]));
    assert_eq!(listing["data"]["entries"][0]["path"], "alias.txt");
    assert_eq!(listing["data"]["entries"][0]["kind"], "special");
    let output_path = fixture.0.join("out");
    let process = extract(&path, &output_path, &[]);
    assert!(!process.status.success());
    assert!(!output_path.exists());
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
        Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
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
