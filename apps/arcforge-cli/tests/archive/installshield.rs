//! InstallShield files from the CLI, against what other readers extract.
use super::arj_chm::{extracts_as_recorded, old_fixture};
use super::*;

fn sample(name: &str) -> PathBuf {
    old_fixture("installshield", name)
}

fn output(command: &str, path: &Path) -> String {
    let output = cli(command, path, &[]);
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The `.Z` archives of InstallShield 3 (#1018).
#[test]
fn installshield_3_archives_list_test_and_extract_what_was_packed() {
    for (name, method) in [
        ("demo.z", "pkware-dcl"),
        ("medium.Z", "pkware-dcl"),
        ("stored.Z", "stored"),
    ] {
        let path = sample(name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "installshield-z", "{info}");
        assert!(output("list", &path).contains(method), "{name}");
        // The format has no checksum, and the report must not say otherwise.
        let text = output("test", &path);
        assert!(text.contains("no checksum"), "{text}");
        assert!(text.contains("0 verified"), "{text}");
        extracts_as_recorded("installshield", name);
    }
}

#[test]
fn an_installshield_3_archive_in_volumes_says_what_it_is() {
    let fixture = Fixture::new();
    let mut bytes = fs::read(sample("stored.Z")).unwrap();
    bytes[10] = 1;
    bytes[30] = 2;
    bytes[31] = 1;
    let path = fixture.0.join("DATA.Z");
    fs::write(&path, bytes).unwrap();
    let failed = cli("list", &path, &["--json"]);
    assert_eq!(failed.status.code(), Some(7));
    let text = String::from_utf8(failed.stderr).unwrap();
    assert!(text.contains("\"installshield_volume\""), "{text}");
}
