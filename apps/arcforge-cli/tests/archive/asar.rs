//! ASAR archives of Electron apps from the CLI (#1039), against the files that
//! `@electron/asar` read.
use super::arj_chm::{extracts_as_recorded, old_fixture};
use super::*;

fn sample(name: &str) -> PathBuf {
    old_fixture("asar", name)
}

#[test]
fn asar_archives_list_test_and_extract() {
    for (name, tested) in [
        ("app.asar", 0),
        ("unpacked.asar", 0),
        ("v3.2.asar", 0),
        // Version 3.0 writes no SHA-256, so a test has nothing to compare.
        ("v3.0.asar", 11),
    ] {
        let path = sample(name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "asar", "{info}");
        let listed = cli("list", &path, &[]);
        let text = String::from_utf8_lossy(&listed.stdout).into_owned();
        assert!(text.contains("native/addon.node"), "{text}");
        assert_eq!(cli("test", &path, &[]).status.code(), Some(tested));
        extracts_as_recorded("asar", name);
    }
}

/// A link is made again from the folder that it is in, and a program can be
/// started when its permission is asked for.
#[cfg(unix)]
#[test]
fn asar_links_and_programs_are_extracted() {
    use std::os::unix::fs::PermissionsExt as _;

    let fixture = Fixture::new();
    let destination = fixture.0.join("out");
    success(extract(
        &sample("app.asar"),
        &destination,
        &["--preserve-metadata"],
    ));
    for (link, target) in [
        ("lib/greeting.js", "greet.js"),
        ("lib/deep/er/up.js", "../../greet.js"),
        ("shortcut", "lib/deep"),
    ] {
        let found = fs::read_link(destination.join(link)).unwrap();
        assert_eq!(found, Path::new(target), "{link}");
        assert!(destination.join(link).exists(), "{link}");
    }
    let mode = |name: &str| {
        let data = fs::metadata(destination.join(name)).unwrap();
        data.permissions().mode() & 0o777
    };
    assert_eq!(mode("bin/run.sh"), 0o755);
    assert_eq!(mode("main.js") & 0o111, 0);
}

/// The files of the missing folder are left out and named, and the others are
/// extracted.
#[test]
fn an_asar_archive_without_the_folder_beside_it_extracts_the_rest() {
    let fixture = Fixture::new();
    let path = fixture.0.join("app.asar");
    fs::copy(sample("unpacked.asar"), &path).unwrap();
    let extracted = extract(&path, &fixture.0.join("out"), &[]);
    assert_eq!(extracted.status.code(), Some(11));
    let report: Value = serde_json::from_slice(&extracted.stdout).unwrap();
    let skipped = report["data"]["report"]["skipped"].as_array().unwrap();
    let paths: Vec<_> = skipped.iter().map(|entry| &entry["path"]).collect();
    assert_eq!(paths, ["native/addon.node", "native/data.bin"], "{report}");
    assert!(fixture.0.join("out/main.js").exists());
    assert!(!fixture.0.join("out/native/data.bin").exists());
    let info = cli("info", &path, &[]);
    let text = String::from_utf8_lossy(&info.stdout).into_owned();
    let expected = "Files beside the archive: 2, in “app.asar.unpacked”. 2 of them cannot be read";
    assert!(text.contains(expected), "{text}");
}
