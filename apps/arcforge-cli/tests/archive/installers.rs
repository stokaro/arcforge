//! install4j, Wise and CreateInstall installers from the CLI, against the
//! files that were packed.
use super::arj_chm::{extracts_as_recorded, old_fixture};
use super::*;

fn sample(name: &str) -> PathBuf {
    old_fixture("installers", name)
}

fn output(command: &str, path: &Path) -> String {
    let output = cli(command, path, &[]);
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Installers for Windows and Unix (#1019).
#[test]
fn install4j_installers_list_test_and_extract_without_running() {
    for name in ["install4j.exe", "install4j.sh"] {
        let path = sample(name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "install4j", "{info}");
        let text = output("info", &path);
        assert!(
            text.contains("Data files: 0.dat (ZIP), 1.dat (LZMA)"),
            "{text}"
        );
        assert_eq!(text.contains("pe@0"), name.ends_with("exe"), "{text}");
        extracts_as_recorded("installers", name);
    }
    let tested = cli("test", &sample("install4j.exe"), &[]);
    assert!(tested.status.success());
    // The runtime archive after the script has no checksum.
    let tested = cli("test", &sample("install4j.sh"), &[]);
    assert_eq!(tested.status.code(), Some(11));
    let text = output("test", &sample("install4j.sh"));
    assert!(text.contains("Installer data/sfx_archive.tar.gz"), "{text}");
}

/// Installers whose files are ZIP entries (#1020).
#[test]
fn wise_installers_list_test_and_extract_without_running() {
    let path = sample("wise.exe");
    let info = success(cli("info", &path, &["--json"]));
    assert_eq!(info["data"]["format"], "wise", "{info}");
    let text = output("info", &path);
    assert!(text.contains("the paths of 3 of the 6 files"), "{text}");
    let text = output("list", &path);
    assert!(text.contains("MAINDIR/lines.txt"), "{text}");
    assert!(text.contains("Installer data/FILE0009.DAT"), "{text}");
    assert!(cli("test", &path, &[]).status.success());
    extracts_as_recorded("installers", "wise.exe");
}

/// Setups with a GEA 2 archive (#1021).
#[test]
fn createinstall_setups_list_test_and_extract_without_running() {
    let path = sample("createinstall.exe");
    let info = success(cli("info", &path, &["--json"]));
    assert_eq!(info["data"]["format"], "createinstall", "{info}");
    let text = output("list", &path);
    assert!(text.contains("lzge"), "{text}");
    assert!(cli("test", &path, &[]).status.success());
    extracts_as_recorded("installers", "createinstall.exe");
}
