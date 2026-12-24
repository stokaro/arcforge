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

/// The files that a Setup program carries (#1017), in its five layouts.
#[test]
fn installshield_setups_list_test_and_extract_without_running() {
    for (name, layout, check) in [
        ("ISSetupStream", "ISSetupStream", "1 of the 3 files"),
        ("InstallShield", "InstallShield", "1 of the 3 files"),
        ("PackageForTheWeb", "PackageForTheWeb", "no checksums"),
        ("coded-list", "List with coded names", "no checksums"),
        ("list", "List of files", "no checksums"),
    ] {
        let name = format!("setup/{name}.exe");
        let path = sample(&name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "installshield-setup", "{info}");
        let text = output("info", &path);
        assert!(text.contains(&format!("Layout: {layout}")), "{text}");
        assert!(text.contains("pe@0"), "{text}");
        let text = output("test", &path);
        assert!(text.contains(check), "{text}");
        extracts_as_recorded("installshield", &name);
    }
    let text = output("info", &sample("setup/coded-list.exe"));
    assert!(text.contains("so each file has a number"), "{text}");
}

/// The cabinets of version 5 and later (#1016), from any file of the set.
#[test]
fn installshield_cabinets_list_test_and_extract_from_any_file_of_the_set() {
    for (version, files) in [("v5", 3), ("v7", 4), ("v17", 4)] {
        for name in ["data1.hdr", "data1.cab", "data2.cab"] {
            let path = sample(&format!("{version}/{name}"));
            let info = success(cli("info", &path, &["--json"]));
            assert_eq!(info["data"]["format"], "installshield-cab", "{info}");
            let listed = output("list", &path);
            assert!(listed.contains("Program_Files/data/noise.bin"), "{listed}");
            let text = output("test", &path);
            assert!(text.contains(&format!("({files} entries")), "{text}");
            assert!(text.contains("has an MD5"), "{text}");
        }
        extracts_as_recorded("installshield", &format!("{version}/data1.hdr"));
    }
}

#[test]
fn a_missing_file_of_an_installshield_cabinet_is_named_and_can_be_given() {
    let fixture = Fixture::new();
    let put = |from: &str, to: &str| {
        let path = fixture.0.join(to);
        fs::copy(sample(from), &path).unwrap();
        path
    };
    let header = put("v5/data1.hdr", "data1.hdr");
    put("v5/data1.cab", "data1.cab");
    let failed = cli("list", &header, &["--json"]);
    assert_eq!(failed.status.code(), Some(17));
    let text = String::from_utf8(failed.stderr).unwrap();
    assert!(text.contains("data2.cab"), "{text}");
    let disk = put("v5/data2.cab", "disk-two.bin");
    let given = format!("data2.cab={}", disk.display());
    let tested = cli("test", &header, &["--sidecar", &given]);
    assert!(tested.status.success(), "{tested:?}");
}
