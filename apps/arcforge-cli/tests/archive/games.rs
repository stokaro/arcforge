//! Game archives from the CLI, against the files that were packed.
use super::*;

/// The files that `research/game-archives/make_fixtures.py` packs.
const INPUTS: [&str; 4] = [
    "text/readme.txt",
    "art/pixels.tga",
    "sound/tone.wav",
    "data/big.bin",
];

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../research/game-archives/fixtures")
        .join(name)
}

fn output(command: &str, path: &Path) -> String {
    let output = cli(command, path, &[]);
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Extract `path` and compare the files with the ones that were packed.
fn extracts_the_inputs(path: &Path) {
    let fixture = Fixture::new();
    let destination = fixture.0.join("out");
    success(extract(path, &destination, &[]));
    for name in INPUTS {
        let packed = fs::read(sample(&format!("inputs/{name}"))).unwrap();
        assert!(
            fs::read(destination.join(name)).unwrap() == packed,
            "{name}"
        );
    }
}

/// Valve VPK 1 and 2 with numbered files (#1023).
#[test]
fn vpk_archives_list_test_and_extract_with_their_numbered_files() {
    for (name, volumes) in [("v1_dir.vpk", 3), ("v2_dir.vpk", 3), ("single.vpk", 1)] {
        let path = sample(name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "vpk", "{info}");
        let text = output("info", &path);
        assert!(text.contains(&format!("Volumes: {volumes}")), "{text}");
        let text = output("test", &path);
        assert!(text.contains("CRC-32 of each file"), "{text}");
        assert!(cli("test", &path, &[]).status.success());
        extracts_the_inputs(&path);
    }
}

#[test]
fn a_missing_numbered_file_of_a_vpk_is_named_and_the_rest_is_extracted() {
    let fixture = Fixture::new();
    for name in ["v1_dir.vpk", "v1_000.vpk"] {
        fs::copy(sample(name), fixture.0.join(name)).unwrap();
    }
    let path = fixture.0.join("v1_dir.vpk");
    let listed = output("list", &path);
    assert!(listed.contains("data/big.bin"), "{listed}");
    let tested = cli("test", &path, &[]);
    assert_eq!(tested.status.code(), Some(11));
    let text = String::from_utf8(tested.stdout).unwrap();
    assert!(text.contains("“v1_001.vpk”, which is missing"), "{text}");

    let destination = fixture.0.join("out");
    let report = success(extract(&path, &destination, &[]));
    let report = &report["data"]["report"];
    let text = report["warnings"].to_string();
    assert!(text.contains("cannot be extracted"), "{text}");
    assert!(text.contains("“v1_001.vpk”, which is missing"), "{text}");
    assert!(destination.join("text/readme.txt").is_file());
    assert!(!destination.join("data/big.bin").exists());

    // The file is read after it is put there.
    fs::copy(sample("v1_001.vpk"), fixture.0.join("v1_001.vpk")).unwrap();
    assert!(cli("test", &path, &[]).status.success());
}
