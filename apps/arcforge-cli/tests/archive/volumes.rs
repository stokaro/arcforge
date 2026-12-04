//! RAR volume sets through the CLI (#84): a set that RAR wrote opens from
//! any volume, a missing volume exits 17 and can be named with --sidecar,
//! and a refused one exits 18.

use super::*;

/// Copy the fixture volumes `names` (under `tests/fixtures/rars`) into
/// the test's folder and return the copies in order.
fn volumes(fixture: &Fixture, names: &[&str]) -> Vec<PathBuf> {
    names
        .iter()
        .map(|name| {
            let from = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/rars")
                .join(name);
            let to = fixture.0.join(from.file_name().expect("a file name"));
            fs::copy(&from, &to).expect("copy a fixture volume");
            to
        })
        .collect()
}

const MULTIVOL: [&str; 3] = [
    "rar50/multivol.part1.rar",
    "rar50/multivol.part2.rar",
    "rar50/multivol.part3.rar",
];

fn failure(output: &Output, code: i32) -> Value {
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stderr).expect("structured failure");
    assert_eq!(value["data"]["exit_code"], code);
    value
}

fn detail(info: &Value, label: &str) -> Option<String> {
    info["data"]["properties"]["format_details"]
        .as_array()
        .unwrap()
        .iter()
        .find(|detail| detail["label"] == label)
        .map(|detail| detail["value"].as_str().unwrap().to_owned())
}

#[test]
fn a_volume_set_opens_from_its_last_volume_and_extracts() {
    let fixture = Fixture::new();
    let set = volumes(&fixture, &MULTIVOL);
    let originals: Vec<Vec<u8>> = set.iter().map(|path| fs::read(path).unwrap()).collect();
    let info = success(cli("info", &set[2], &["--json"]));
    assert_eq!(info["data"]["properties"]["volume_count"], 3);
    assert_eq!(
        detail(&info, "Opened from").as_deref(),
        Some("volume 3 (multivol.part3.rar)")
    );
    assert!(
        detail(&info, "Volume files")
            .unwrap()
            .starts_with("1. multivol.part1.rar")
    );
    let from_first = success(cli("list", &set[0], &["--json"]));
    let from_last = success(cli("list", &set[2], &["--json"]));
    assert_eq!(from_first["data"]["entries"], from_last["data"]["entries"]);

    let report = success(cli("test", &set[1], &["--json"]));
    assert_eq!(report["data"]["report"]["outcome"], "verified", "{report}");
    assert_eq!(report["data"]["report"]["whole_archive"], true, "{report}");

    let destination = fixture.0.join("out");
    let extracted = success(extract(&set[2], &destination, &[]));
    assert_eq!(extracted["data"]["report"]["status"], "completed", "{extracted}");
    for (path, original) in set.iter().zip(&originals) {
        assert_eq!(&fs::read(path).unwrap(), original, "the set is not written");
    }
    // An edit is refused with the reason.
    let output = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .args(["delete", "--json", "--entry", "0", "--output"])
        .arg(fixture.0.join("smaller.rar"))
        .arg("--")
        .arg(&set[0])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("volume set"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_missing_volume_exits_17_and_can_be_named_with_sidecar() {
    let fixture = Fixture::new();
    let set = volumes(&fixture, &MULTIVOL);
    let elsewhere = fixture.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let moved = elsewhere.join("second part.bin");
    fs::rename(&set[1], &moved).unwrap();

    let value = failure(&cli("list", &set[0], &["--json"]), 17);
    assert_eq!(value["data"]["open_failure"]["kind"], "missing_sidecar");
    assert_eq!(
        value["data"]["open_failure"]["reference"],
        "multivol.part2.rar"
    );

    let output = cli("list", &set[0], &[]);
    assert_eq!(output.status.code(), Some(17));
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
        message.contains("--sidecar multivol.part2.rar=PATH"),
        "{message}"
    );

    let sidecar = format!("multivol.part2.rar={}", moved.display());
    let listing = success(cli("list", &set[0], &["--json", "--sidecar", &sidecar]));
    assert!(!listing["data"]["entries"].as_array().unwrap().is_empty());
    let destination = fixture.0.join("out");
    let extracted = success(extract(&set[2], &destination, &["--sidecar", &sidecar]));
    assert_eq!(extracted["data"]["report"]["status"], "completed", "{extracted}");
}

#[cfg(unix)]
#[test]
fn a_volume_that_is_a_link_is_refused_with_exit_18() {
    let fixture = Fixture::new();
    let set = volumes(&fixture, &MULTIVOL);
    let elsewhere = fixture.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let moved = elsewhere.join("multivol.part2.rar");
    fs::rename(&set[1], &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &set[1]).unwrap();
    let value = failure(&cli("list", &set[0], &["--json"]), 18);
    assert_eq!(value["data"]["open_failure"]["kind"], "sidecar_denied");
}

#[test]
fn sidecar_needs_a_name_and_a_path() {
    let fixture = Fixture::new();
    let set = volumes(&fixture, &MULTIVOL);
    for value in ["multivol.part2.rar", "=elsewhere", "multivol.part2.rar="] {
        let output = cli("list", &set[0], &["--sidecar", value]);
        assert_eq!(output.status.code(), Some(2), "{value}");
    }
    let output = cli(
        "list",
        &set[0],
        &["--sidecar", "a=one", "--sidecar", "a=two"],
    );
    assert_eq!(output.status.code(), Some(2));
}
