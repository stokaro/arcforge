//! `afc create` names what the new archive does not have and ends with 11
//! then (#1153).

use super::*;

fn create(args: &[&str], paths: &[&Path]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("create")
        .args(args)
        .arg("--")
        .args(paths)
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

/// A folder with a file and a folder that nobody can read or, on Windows, an
/// input that is not there. Returns what to pack.
fn inputs(fixture: &Fixture) -> Vec<PathBuf> {
    let root = fixture.0.join("in");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("file.txt"), b"data").unwrap();
    vec![root, fixture.0.join("gone.txt")]
}

#[test]
fn a_new_archive_without_an_input_ends_with_11_and_names_it() {
    let fixture = Fixture::new();
    let inputs = inputs(&fixture);
    let paths = |archive: &'static str| -> Vec<PathBuf> {
        let archive = fixture.0.join(archive);
        std::iter::once(archive).chain(inputs.clone()).collect()
    };
    for name in ["a.zip", "a.tar", "a.7z"] {
        let paths = paths(name);
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let (code, _, error) = create(&[], &paths);
        assert_eq!(code, Some(4), "{name}: {error}");
        assert!(!paths[0].exists(), "{name}");
        let (code, text, error) = create(&["--skip-problems"], &paths);
        assert_eq!(code, Some(11), "{name}: {error}");
        assert!(
            text.contains("\nSkipped: gone.txt (does not exist)\n"),
            "{name}: {text}"
        );
        assert_eq!(
            text.lines().last(),
            Some("The archive was created without 1 item. Each “Skipped” line above says why."),
            "{name}: {text}"
        );
        assert!(paths[0].exists(), "{name}");
    }
    let paths = paths("b.zip");
    let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    let (code, text, _) = create(&["--skip-problems", "--json"], &paths);
    assert_eq!(code, Some(11));
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    let report = &document["data"]["report"];
    assert_eq!(
        report["left_out"],
        serde_json::json!([{"path": "gone.txt", "reason": {"kind": "missing"}}])
    );
    assert_eq!(report["skipped"], 1);
    assert_eq!(report["notes"], serde_json::json!([]));
}

/// `--quiet` says nothing of an archive that has everything, and still says
/// what is missing.
#[cfg(unix)]
#[test]
fn quiet_names_a_link_that_a_7z_does_not_have() {
    let fixture = Fixture::new();
    let root = inputs(&fixture).remove(0);
    let archive = |name: &str| fixture.0.join(name);
    let (code, text, _) = create(&["--quiet"], &[&archive("whole.7z"), &root]);
    assert_eq!((code, text.as_str()), (Some(0), ""));
    std::os::unix::fs::symlink("file.txt", root.join("link")).unwrap();
    let (code, text, _) = create(&["--quiet"], &[&archive("a.7z"), &root]);
    assert_eq!(code, Some(11));
    assert!(text.contains("Skipped: in/link (is a link; "), "{text}");
    // A ZIP stores the link.
    let (code, text, _) = create(&["--quiet"], &[&archive("a.zip"), &root]);
    assert_eq!((code, text.as_str()), (Some(0), ""));
    // A pattern is the choice of the user.
    let args = ["--quiet", "--exclude", "link"];
    let (code, text, _) = create(&args, &[&archive("b.7z"), &root]);
    assert_eq!((code, text.as_str()), (Some(0), ""));
}

#[test]
fn separate_archives_name_the_input_that_has_none() {
    let fixture = Fixture::new();
    let inputs = inputs(&fixture);
    let out = fixture.0.join("out");
    fs::create_dir(&out).unwrap();
    let paths: Vec<&Path> = inputs.iter().map(PathBuf::as_path).collect();
    let each = out.to_str().unwrap();
    let args = ["--each", each, "--format", "zip", "--skip-problems"];
    let (code, text, error) = create(&args, &paths);
    assert_eq!(code, Some(11), "{error}");
    assert!(
        text.contains("\nSkipped: gone.txt (does not exist)\n"),
        "{text}"
    );
    fs::remove_file(out.join("in.zip")).unwrap();
    let args = [&args[..], &["--json"]].concat();
    let (code, text, _) = create(&args, &paths);
    assert_eq!(code, Some(11));
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(document["data"]["left_out"][0]["path"], "gone.txt");
    assert_eq!(
        document["data"]["archives"][0]["left_out"],
        serde_json::json!([])
    );
}

#[test]
fn an_update_without_an_input_ends_with_11_and_names_it() {
    let fixture = Fixture::new();
    let archive = fixture.0.join("a.zip");
    let (first, second) = (fixture.0.join("first"), fixture.0.join("second"));
    fs::write(&first, b"first").unwrap();
    fs::write(&second, b"second").unwrap();
    let gone = fixture.0.join("gone.txt");
    let (code, _, error) = create(&[], &[&archive, &first]);
    assert_eq!(code, Some(0), "{error}");
    let update = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_afc"))
            .arg("update")
            .arg(&archive)
            .args([&second, &gone])
            .args(args)
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (
            output.status.code(),
            text(output.stdout),
            text(output.stderr),
        )
    };
    let before = fs::read(&archive).unwrap();
    assert_eq!(update(&["--in-place"]).0, Some(4));
    assert_eq!(fs::read(&archive).unwrap(), before);

    let copy = fixture.0.join("copy.zip");
    let copied = copy.to_str().unwrap();
    let (code, text, error) = update(&["--skip-problems", "-o", copied]);
    assert_eq!(code, Some(11), "{error}");
    assert!(text.starts_with("Saved "), "{text}");
    assert!(
        text.contains("\nSkipped: gone.txt (does not exist)\n"),
        "{text}"
    );
    assert!(
        text.contains("The archive was saved without 1 item."),
        "{text}"
    );
    let (code, text, _) = update(&["--skip-problems", "--in-place", "--json"]);
    assert_eq!(code, Some(11));
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    let data = &document["data"];
    assert_eq!(data["left_out"][0]["path"], "gone.txt");
    assert_eq!(data["notes"], serde_json::json!([]));
    assert_eq!(
        (&data["changed"], &data["report"]["files_added"]),
        (&true.into(), &1.into())
    );
}
