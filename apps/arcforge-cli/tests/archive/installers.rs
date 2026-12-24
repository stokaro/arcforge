//! install4j installers from the CLI, against the files that were packed.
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
