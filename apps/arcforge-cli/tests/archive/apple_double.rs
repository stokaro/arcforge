//! AppleDouble files in a ZIP (#553): the CLI names what each describes and
//! holds, and extraction treats them as it treats a TAR's.

use super::*;

fn finder_zip(fixture: &Fixture) -> PathBuf {
    let archive = fixture.0.join("ditto.zip");
    fs::write(
        &archive,
        fixture_bytes(include_str!(
            "../../../../tests/fixtures/ditto-macos-appledouble-sequestered.zip.hex"
        )),
    )
    .unwrap();
    archive
}

fn entry_id(entries: &[Value], path: &str) -> String {
    entries
        .iter()
        .find(|entry| entry["path"] == path)
        .unwrap_or_else(|| panic!("{path} is listed"))["id"]
        .as_u64()
        .unwrap()
        .to_string()
}

/// Without `--entry`, info reads nothing and says so; with it, the selected
/// AppleDouble files are read and their kinds and sizes shown.
#[test]
fn info_names_what_an_apple_double_file_describes_and_holds() {
    let fixture = Fixture::new();
    let archive = finder_zip(&fixture);
    let info = success(cli("info", &archive, &["--json"]));
    let entries = info["data"]["entry_properties"].as_array().unwrap().clone();
    let member = entries
        .iter()
        .find(|entry| entry["path"] == "__MACOSX/Notes/._a.txt")
        .unwrap();
    assert_eq!(member["apple_double"]["describes"], "Notes/a.txt");
    assert_eq!(member["apple_double"]["layout"], "sequestered");
    assert_eq!(member["apple_double"]["content"]["state"], "not_read");
    let a = entry_id(&entries, "Notes/a.txt");
    let member_id = entry_id(&entries, "__MACOSX/Notes/._a.txt");
    assert_eq!(
        member["apple_double"]["target"],
        json!({"kind": "entry", "entry_id": a.parse::<u64>().unwrap()})
    );
    let item = entries
        .iter()
        .find(|entry| entry["path"] == "Notes/a.txt")
        .unwrap();
    assert_eq!(
        item["apple_double_members"],
        json!([member_id.parse::<u64>().unwrap()])
    );
    // An ordinary file has neither field.
    let b = entries
        .iter()
        .find(|entry| entry["path"] == "Notes/Sub/d.txt")
        .unwrap();
    assert!(b.get("apple_double").is_none());

    let info = success(cli("info", &archive, &["--json", "--entry", &member_id]));
    let content = &info["data"]["entry_properties"][0]["apple_double"]["content"];
    assert_eq!(content["state"], "metadata", "{content}");
    assert_eq!(content["summary"]["finder_info"], true);
    assert!(
        content["summary"]["attributes"]
            .as_array()
            .unwrap()
            .contains(&json!({"name": "com.example.note", "bytes": 14})),
        "{content}"
    );

    let text = cli("info", &archive, &["--entry", &member_id]);
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    let line = format!(
        "Entry {member_id}: AppleDouble file for Notes/a.txt (entry {a}); holds only macOS metadata: Finder info, "
    );
    assert!(text.contains(&line), "{text}");
    assert!(text.contains("com.example.note (14 bytes)"), "{text}");
    let text = cli("info", &archive, &["--entry", &a]);
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(
        text.contains(&format!(
            "Entry {a}: macOS metadata named in AppleDouble entries {member_id}\n"
        )),
        "{text}"
    );
}

/// Leave Out writes no `__MACOSX` folder and reports each file; a selected
/// file brings its metadata only with apply; a selected AppleDouble file
/// alone writes nothing.
#[test]
fn extraction_treats_a_finder_zip_like_a_tar_from_macos() {
    let fixture = Fixture::new();
    let archive = finder_zip(&fixture);
    let preview = success(extract(
        &archive,
        &fixture.0.join("never"),
        &["--dry-run", "--apple-double", "skip"],
    ));
    let planned = preview["data"]["apple_double"].as_array().unwrap();
    assert_eq!(planned.len(), 5, "{planned:?}");
    assert!(planned.iter().all(|item| item["action"] == "skip"));

    let left_out = fixture.0.join("left-out");
    let report = success(extract(&archive, &left_out, &["--apple-double", "skip"]));
    assert_eq!(
        report["data"]["report"]["apple_double"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    assert!(!left_out.join("__MACOSX").exists());
    assert_eq!(fs::read(left_out.join("Notes/a.txt")).unwrap(), b"alpha\n");

    let kept = fixture.0.join("kept");
    success(extract(&archive, &kept, &["--apple-double", "keep"]));
    assert!(kept.join("__MACOSX/Notes/._a.txt").is_file());

    let info = success(cli("info", &archive, &["--json"]));
    let entries = info["data"]["entry_properties"].as_array().unwrap().clone();
    let a = entry_id(&entries, "Notes/a.txt");
    let member = entry_id(&entries, "__MACOSX/Notes/._a.txt");

    let only_member = fixture.0.join("only-member");
    success(extract(
        &archive,
        &only_member,
        &["--entry", &member, "--apple-double", "skip"],
    ));
    assert!(!only_member.join("Notes/a.txt").exists());
    assert!(!only_member.join("__MACOSX").exists());

    let selected = fixture.0.join("selected-keep");
    success(extract(
        &archive,
        &selected,
        &["--entry", &a, "--apple-double", "keep"],
    ));
    assert!(selected.join("Notes/a.txt").is_file());
    assert!(!selected.join("__MACOSX").exists());

    #[cfg(target_os = "macos")]
    {
        let applied = fixture.0.join("selected-apply");
        let report = success(extract(
            &archive,
            &applied,
            &["--entry", &a, "--apple-double", "apply"],
        ));
        let outcomes = report["data"]["report"]["apple_double"].as_array().unwrap();
        assert_eq!(outcomes.len(), 1, "{outcomes:?}");
        assert_eq!(outcomes[0]["result"], "applied");
        let mut value = [0; 64];
        let length = rustix::fs::getxattr(
            applied.join("Notes/a.txt"),
            "com.example.note",
            &mut value[..],
        )
        .unwrap();
        assert_eq!(&value[..length], b"tagged by test");
        assert!(!applied.join("__MACOSX").exists());
    }
}
