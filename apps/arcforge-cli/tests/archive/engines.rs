//! Game engine archives from the CLI, against the files that were packed.
use super::arj_chm::{extracts_as_recorded, old_fixture};
use super::*;

fn sample(name: &str) -> PathBuf {
    old_fixture("game-engines", name)
}

fn output(command: &str, path: &Path) -> String {
    let output = cli(command, path, &[]);
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Packages that Godot wrote (#1028).
#[test]
fn godot_packages_list_test_and_extract() {
    for (name, version, tested) in [
        // Godot 3 writes no MD5, so a test has nothing to compare.
        ("godot3.6.pck", "PCK version: 1", 11),
        ("godot4.4.1.pck", "PCK version: 2", 0),
        ("godot4.6.pck", "PCK version: 3", 0),
        ("godot4.8.pck", "PCK version: 4", 0),
    ] {
        let path = sample(name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "godot-pck", "{info}");
        let text = output("info", &path);
        assert!(text.contains(version), "{text}");
        assert!(output("list", &path).contains("art/pixels.tga"));
        let report = cli("test", &path, &[]);
        assert_eq!(report.status.code(), Some(tested), "{name}");
        extracts_as_recorded("game-engines", name);
    }
}

/// The message names the missing key, and nothing is written.
#[test]
fn an_encrypted_godot_package_is_refused_with_its_reason() {
    let refused = cli("list", &sample("godot4.6-encrypted.pck"), &[]);
    assert!(!refused.status.success());
    let text = String::from_utf8_lossy(&refused.stderr).into_owned();
    assert!(text.contains("its list of files is encrypted"), "{text}");
}

/// Archives of Ren'Py, whose first version is two files (#1029).
#[test]
fn renpy_archives_list_test_and_extract() {
    for (name, version) in [
        ("renpy1.rpi", "RPA version: 1.0"),
        ("renpy2.rpa", "RPA version: 2.0"),
        ("renpy3.rpa", "RPA version: 3.0"),
        ("rpatool3.rpa", "RPA version: 3.0"),
    ] {
        let path = sample(name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "renpy", "{info}");
        let text = output("info", &path);
        assert!(text.contains(version), "{text}");
        assert!(output("list", &path).contains("art/pixels.tga"));
        // The format has no checksum, so a test has nothing to compare.
        let report = cli("test", &path, &[]);
        assert_eq!(report.status.code(), Some(11), "{name}");
        extracts_as_recorded("game-engines", name);
    }
}

/// Archives of RPG Maker XP and VX Ace (#1030).
#[test]
fn rpg_maker_archives_list_test_and_extract() {
    for (name, version) in [
        ("xp.rgssad", "Archive version: 1"),
        ("ace.rgss3a", "Archive version: 3"),
    ] {
        let path = sample(name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "rpg-maker", "{info}");
        let text = output("info", &path);
        assert!(text.contains(version), "{text}");
        assert!(output("list", &path).contains("art/pixels.tga"));
        let report = cli("test", &path, &[]);
        assert_eq!(report.status.code(), Some(11), "{name}");
        extracts_as_recorded("game-engines", name);
    }
}

/// MPQ archives (#1026, #1027). Only version 4 always has checksums.
#[test]
fn mpq_archives_list_test_and_extract() {
    for (name, version, tested) in [
        ("v1-languages.mpq", "MPQ version: 1", 11),
        ("v2-bzip2.mpq", "MPQ version: 2", 11),
        ("starcraft2.mpq", "MPQ version: 4", 0),
        ("warcraft3.w3x", "MPQ version: 1", 11),
        ("v4-lzma.mpq", "MPQ version: 4", 0),
        ("v4-later.mpq", "MPQ version: 4", 0),
    ] {
        let path = sample(name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "mpq", "{info}");
        let text = output("info", &path);
        assert!(text.contains(version), "{text}");
        assert!(output("list", &path).contains("text/readme.txt"));
        let report = cli("test", &path, &[]);
        assert_eq!(report.status.code(), Some(tested), "{name}");
        extracts_as_recorded("game-engines", name);
    }
    // A method that nobody knows, which only the data of the file has (#1067).
    let fixture = Fixture::new();
    let mut bytes = fs::read(sample("v2-bzip2.mpq")).unwrap();
    assert_eq!(bytes[52..56], *b"\x10BZh");
    bytes[52] = 4;
    let path = fixture.0.join("other method.mpq");
    fs::write(&path, bytes).unwrap();
    let output = fixture.0.join("out");
    let report = left_out(extract(&path, &output, &[]));
    assert_eq!(report["status"], "completed", "{report}");
    let skipped = report["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "{report}");
    assert_eq!(skipped[0]["reason"], "not_read");
    let missing = skipped[0]["path"].as_str().unwrap();
    assert!(!output.join(missing).exists());
    assert!(report["files_written"].as_u64().unwrap() > 1, "{report}");
    let note = report["warnings"][0].as_str().unwrap();
    assert!(
        note.starts_with(&format!("“{missing}” cannot be extracted: "))
            && note.contains("unknown compression method 0x04"),
        "{note}"
    );

    // A file that cannot be read does not stop the others.
    let report = cli("test", &sample("v1-encrypted-nolist.mpq"), &["--json"]);
    let text = String::from_utf8_lossy(&report.stdout).into_owned();
    assert!(
        text.contains("the archive does not have the name"),
        "{text}"
    );
}

/// Unity bundles, and the data of a build for the web (#1031).
#[test]
fn unity_bundles_list_test_and_extract() {
    for (name, version, compression) in [
        ("unityfs-stored.bundle", "UnityFS 6", "Stored"),
        ("unityfs-lz4.bundle", "UnityFS 6", "LZ4"),
        ("unityfs-v7.bundle", "UnityFS 7", "LZMA"),
        ("unityfs-v8.bundle", "UnityFS 8", "LZ4"),
        ("unityfs-v9.bundle", "UnityFS 9", "LZ4"),
        ("old.unityraw", "UnityRaw 3", "Stored"),
        ("old.unity3d", "UnityWeb 3", "LZMA"),
        ("web.data", "UnityWebData 1.0", "Stored"),
    ] {
        let path = sample(name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "unity", "{info}");
        let text = output("info", &path);
        assert!(text.contains(&format!("Bundle: {version}\n")), "{text}");
        assert!(
            text.contains(&format!("Compression: {compression}\n")),
            "{text}"
        );
        let report = cli("test", &path, &[]);
        assert_eq!(report.status.code(), Some(11), "{name}");
        extracts_as_recorded("game-engines", name);
    }
}
