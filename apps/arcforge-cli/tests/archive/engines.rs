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
    // A file that cannot be read does not stop the others.
    let report = cli("test", &sample("v1-encrypted-nolist.mpq"), &["--json"]);
    let text = String::from_utf8_lossy(&report.stdout).into_owned();
    assert!(
        text.contains("the archive does not have the name"),
        "{text}"
    );
}
