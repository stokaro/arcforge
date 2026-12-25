//! ARJ archives (#994) and CHM help files (#995) from the CLI, against the
//! files that were packed.
use super::*;
use sha2::{Digest, Sha256};

pub(super) fn old_fixture(folder: &str, name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(folder)
        .join(name)
}

/// The size, SHA-256 and path of each file that the manifest of `folder`
/// records for `fixture`.
fn recorded(folder: &str, fixture: &str) -> Vec<(u64, String, String)> {
    fs::read_to_string(old_fixture(folder, "manifest.txt"))
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix(&format!("entry {fixture} ")))
        .map(|line| {
            let mut fields = line.splitn(3, ' ');
            let mut next = || fields.next().unwrap().to_owned();
            (next().parse().unwrap(), next(), next())
        })
        .collect()
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Windows creates symbolic links only in Developer Mode or with a privilege.
/// Without them the links are left out, and the report names them.
pub(super) fn only_links_missing(output: &Output) {
    let report: Value = serde_json::from_slice(&output.stdout).expect("a report");
    let skipped = report["data"]["report"]["skipped"].as_array().unwrap();
    let left_out = |entry: &Value| cfg!(windows) && entry["reason"] == "link_not_created";
    assert!(skipped.iter().all(left_out), "{report}");
    let expected = if skipped.is_empty() { 0 } else { 11 };
    assert_eq!(output.status.code(), Some(expected), "{report}");
}

/// Extract `archive` and compare every file with the manifest.
pub(super) fn extracts_as_recorded(folder: &str, name: &str) {
    let fixture = Fixture::new();
    let destination = fixture.0.join("out");
    only_links_missing(&extract(&old_fixture(folder, name), &destination, &[]));
    let files = recorded(folder, name);
    assert!(!files.is_empty(), "{name}");
    for (size, digest, path) in files {
        let bytes = fs::read(destination.join(&path)).unwrap();
        assert_eq!(
            (bytes.len() as u64, sha256(&bytes)),
            (size, digest),
            "{path}"
        );
    }
}

#[test]
fn arj_archives_list_test_and_extract_what_was_packed() {
    for (name, method) in [
        ("method1.arj", "arj1"),
        ("method2.arj", "arj2"),
        ("method3.arj", "arj3"),
        ("method4.arj", "arj4"),
    ] {
        let path = old_fixture("arj", name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "arj", "{info}");
        let listed = cli("list", &path, &[]);
        let text = String::from_utf8_lossy(&listed.stdout).into_owned();
        assert!(text.contains(method) && text.contains("text.txt"), "{text}");
        let tested = cli("test", &path, &[]);
        let text = String::from_utf8_lossy(&tested.stdout).into_owned();
        assert!(tested.status.success(), "{text}");
        extracts_as_recorded("arj", name);
    }
}

#[test]
fn arj_encrypted_files_and_volumes_say_what_they_are() {
    let fixture = Fixture::new();
    let garbled = old_fixture("arj", "garbled.arj");
    let listed = success(cli("list", &garbled, &["--json"]));
    let warning = listed["data"]["entries"][0]["warnings"][0]
        .as_str()
        .unwrap();
    assert!(warning.contains("encrypted (garbled)"), "{warning}");
    let extracted = extract(&garbled, &fixture.0.join("out"), &[]);
    assert_eq!(extracted.status.code(), Some(11));
    let report: Value = serde_json::from_slice(&extracted.stdout).unwrap();
    let skipped = &report["data"]["report"]["skipped"][0];
    assert_eq!(skipped["path"], "text.txt", "{report}");
    assert_eq!(skipped["reason"], "not_read", "{report}");
    assert!(!fixture.0.join("out/text.txt").exists());

    for name in ["volume.arj", "volume.a01"] {
        let failed = cli("list", &old_fixture("arj", name), &[]);
        assert!(!failed.status.success());
        let text = String::from_utf8(failed.stderr).unwrap();
        assert!(
            text.contains("is one volume of an ARJ archive in several files."),
            "{text}"
        );
    }
}

#[test]
fn chm_files_list_test_and_extract_what_was_packed() {
    let path = old_fixture("chm", "pages.chm");
    let info = cli("info", &path, &[]);
    let text = String::from_utf8_lossy(&info.stdout).into_owned();
    assert!(
        text.contains("Pages") && text.contains("index.html"),
        "{text}"
    );
    let listed = success(cli("list", &path, &["--json"]));
    let entries = listed["data"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 5, "{listed}");
    assert!(!listed.to_string().contains("::DataSpace"), "{listed}");
    // The format has no checksum, and the report must not say otherwise.
    let tested = cli("test", &path, &[]);
    let text = String::from_utf8_lossy(&tested.stdout).into_owned();
    assert!(text.contains("no checksum"), "{text}");
    extracts_as_recorded("chm", "pages.chm");
}
