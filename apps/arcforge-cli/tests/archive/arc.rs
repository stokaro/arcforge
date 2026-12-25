//! ARC archives (#1048) from the CLI, against the files that were packed.
use super::arj_chm::{extracts_as_recorded, old_fixture};
use super::*;

#[test]
fn arc_archives_list_test_and_extract_what_was_packed() {
    for (name, method) in [
        ("stored.arc", "stored"),
        ("crunched.arc", "squeezed"),
        ("squashed.arc", "squashed"),
        ("method1.arc", "stored"),
        ("method5.arc", "crunched"),
        ("method6.arc", "crunched"),
        ("method7.arc", "crunched"),
    ] {
        let path = old_fixture("arc", name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "arc", "{info}");
        let listed = cli("list", &path, &[]);
        let text = String::from_utf8_lossy(&listed.stdout).into_owned();
        assert!(text.contains(method) && text.contains("text.txt"), "{text}");
        let tested = cli("test", &path, &[]);
        let text = String::from_utf8_lossy(&tested.stdout).into_owned();
        assert!(tested.status.success(), "{text}");
        extracts_as_recorded("arc", name);
    }
}

/// PAK is ARC with two more methods. A file with one of them is named and
/// left out, and the others are extracted.
#[test]
fn arc_names_the_methods_of_pak_and_extracts_the_rest() {
    let fixture = Fixture::new();
    let mut bytes = fs::read(old_fixture("arc", "squashed.arc")).unwrap();
    assert_eq!(bytes[..2], [0x1a, 9]);
    bytes[1] = 11;
    let path = fixture.0.join("old.pak");
    fs::write(&path, bytes).unwrap();
    let listed = success(cli("list", &path, &["--json"]));
    let warning = listed["data"]["entries"][0]["warnings"][0]
        .as_str()
        .unwrap();
    assert!(warning.contains("Distilled"), "{warning}");
    let extracted = extract(&path, &fixture.0.join("out"), &[]);
    assert_eq!(extracted.status.code(), Some(11));
    let report: Value = serde_json::from_slice(&extracted.stdout).unwrap();
    let skipped = &report["data"]["report"]["skipped"][0];
    assert_eq!(skipped["path"], "mixed.txt", "{report}");
    assert_eq!(skipped["reason"], "not_read", "{report}");
    assert!(!fixture.0.join("out/mixed.txt").exists());
    assert_eq!(
        fs::read(fixture.0.join("out/text.txt")).unwrap().len(),
        5631
    );
}
