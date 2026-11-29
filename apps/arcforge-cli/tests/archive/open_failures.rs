//! Why a file does not open, with an exit code for each case, and
//! `--scan-entries` for a ZIP without its end (#150).

use super::*;

/// The sample ZIP cut off before its central directory, as an interrupted
/// download leaves it.
fn incomplete(fixture: &Fixture) -> PathBuf {
    let bytes = fs::read(fixture.path()).unwrap();
    let directory = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .expect("the sample has a central directory");
    let path = fixture.0.join("download.zip");
    fs::write(&path, &bytes[..directory]).unwrap();
    path
}

fn failure(path: &Path) -> (i32, Value) {
    let output = cli("list", path, &["--json"]);
    assert!(output.stdout.is_empty());
    let value: Value = serde_json::from_slice(&output.stderr).expect("structured error");
    (output.status.code().unwrap(), value)
}

#[test]
fn each_kind_of_file_that_does_not_open_has_its_own_error_and_exit_code() {
    let fixture = Fixture::new();
    let write = |name: &str, bytes: &[u8]| {
        let path = fixture.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    let cases = [
        (write("empty.zip", b""), 5, json!({"kind": "empty"})),
        (
            write("report.zip", b"%PDF-1.7\n%..."),
            6,
            json!({"kind": "not_archive", "content": "a PDF document"}),
        ),
        (
            write("photos.zip", b"Rar!\x1a\x07\x01\x00more"),
            7,
            json!({"kind": "unsupported_format", "format": "RAR"}),
        ),
        (incomplete(&fixture), 8, json!({"kind": "incomplete"})),
    ];
    for (path, code, expected) in cases {
        let (status, value) = failure(&path);
        assert_eq!(status, code, "{value}");
        assert_eq!(value["data"]["exit_code"], code);
        let diagnosis = &value["data"]["open_failure"];
        for (key, wanted) in expected.as_object().unwrap() {
            assert_eq!(&diagnosis[key], wanted, "{value}");
        }
        assert!(diagnosis["technical"].is_string(), "{value}");
    }

    // A damaged directory: its first record lost its signature.
    let mut bytes = fs::read(fixture.path()).unwrap();
    let directory = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    bytes[directory + 3] = 0x7f;
    let (status, value) = failure(&write("damaged.zip", &bytes));
    assert_eq!(status, 9, "{value}");
    assert_eq!(value["data"]["open_failure"]["kind"], "damaged");
}

#[test]
fn text_output_explains_and_offers_the_scan() {
    let fixture = Fixture::new();
    let path = incomplete(&fixture);
    let output = cli("list", &path, &[]);
    assert_eq!(output.status.code(), Some(8));
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(
        text.starts_with("arcforge-cli: “download.zip” is incomplete.\n"),
        "{text}"
    );
    assert!(text.contains("--scan-entries"), "{text}");
    assert!(text.contains("Technical detail: "), "{text}");
    assert!(!text.contains("(null)"));
}

#[test]
fn scan_entries_lists_and_extracts_what_the_headers_describe() {
    let fixture = Fixture::new();
    let path = incomplete(&fixture);
    let before = fs::read(&path).unwrap();
    let listed = success(cli("list", &path, &["--json", "--scan-entries"]));
    let entries = listed["data"]["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 2, "{listed}");
    assert!(
        entries.iter().all(|entry| entry["warnings"][0]
            .as_str()
            .unwrap()
            .starts_with("Recovered")),
        "{listed}"
    );
    assert_eq!(listed["data"]["capabilities"]["id"], "zip-recovered");

    let destination = fixture.0.join("out");
    let output = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .args(["extract", "--json", "--scan-entries", "--output"])
        .arg(&destination)
        .arg("--")
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read(destination.join("hello.txt")).unwrap(),
        b"Hello from ArcForge.\n"
    );
    assert_eq!(fs::read(&path).unwrap(), before, "the scan only reads");

    let refused = cli(
        "delete",
        &path,
        &["--scan-entries", "--entry", "0", "--in-place"],
    );
    assert_eq!(refused.status.code(), Some(2));
}
