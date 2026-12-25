//! The warnings of an archive in the text output (#1060): on standard error
//! after the result, once, without a change of the exit code.
use super::arj_chm::old_fixture;
use super::*;

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// An ARJ set whose second volume is missing.
fn cut_set(fixture: &Fixture) -> PathBuf {
    for name in ["parts.arj", "parts.a02"] {
        fs::copy(old_fixture("arj", name), fixture.0.join(name)).unwrap();
    }
    fixture.0.join("parts.arj")
}

#[test]
fn a_missing_volume_is_told_by_info_list_and_test() {
    let fixture = Fixture::new();
    let archive = cut_set(&fixture);
    let info = success(cli("info", &archive, &["--json"]));
    let warnings: Vec<_> = info["data"]["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|warning| format!("Warning: {}\n", warning.as_str().unwrap()))
        .collect();
    assert!(warnings.concat().contains("parts.a01"), "{warnings:?}");

    for (command, args, code) in [
        ("info", [].as_slice(), 0),
        ("list", &[], 0),
        ("list", &["--csv"], 0),
        // As before, the exit code says that the set is not whole.
        ("test", &[], 10),
        // Only notes are left out, not warnings.
        ("info", &["--quiet"], 0),
        ("list", &["--quiet"], 0),
        ("test", &["--quiet"], 10),
    ] {
        let output = cli(command, &archive, args);
        let what = format!("{command} {args:?}");
        assert_eq!(output.status.code(), Some(code), "{what}");
        assert_eq!(text(&output.stderr), warnings.concat(), "{what}");
        assert!(!output.stdout.is_empty(), "{what}");
        assert!(!text(&output.stdout).contains("Warning: "), "{what}");
    }

    // JSON has the warnings as data, and standard error only documents.
    for command in ["list", "test"] {
        let output = cli(command, &archive, &["--json"]);
        assert!(output.stderr.is_empty(), "{}", text(&output.stderr));
    }
}

#[test]
fn an_archive_without_warnings_writes_nothing_to_standard_error() {
    let fixture = Fixture::new();
    for command in ["info", "list", "test"] {
        let output = cli(command, &fixture.path(), &[]);
        assert!(output.status.success());
        assert!(output.stderr.is_empty(), "{}", text(&output.stderr));
    }
}
