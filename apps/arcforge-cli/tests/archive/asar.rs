//! ASAR archives of Electron apps from the CLI (#1039), against the files that
//! `@electron/asar` read.
use super::arj_chm::{extracts_as_recorded, old_fixture};
use super::wim::entry_id;
use super::*;

fn sample(name: &str) -> PathBuf {
    old_fixture("asar", name)
}

#[test]
fn asar_archives_list_test_and_extract() {
    for (name, tested) in [
        ("app.asar", 0),
        ("unpacked.asar", 0),
        ("v3.2.asar", 0),
        // Version 3.0 writes no SHA-256, so a test has nothing to compare.
        ("v3.0.asar", 11),
    ] {
        let path = sample(name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "asar", "{info}");
        let listed = cli("list", &path, &[]);
        let text = String::from_utf8_lossy(&listed.stdout).into_owned();
        assert!(text.contains("native/addon.node"), "{text}");
        assert_eq!(cli("test", &path, &[]).status.code(), Some(tested));
        extracts_as_recorded("asar", name);
    }
}

/// A link is made again from the folder that it is in, and a program can be
/// started when its permission is asked for.
#[cfg(unix)]
#[test]
fn asar_links_and_programs_are_extracted() {
    use std::os::unix::fs::PermissionsExt as _;

    let fixture = Fixture::new();
    // Version 3.0 wrote no checksums.
    for name in ["app.asar", "v3.0.asar"] {
        let destination = fixture.0.join(name);
        success(extract(
            &sample(name),
            &destination,
            &["--preserve-metadata"],
        ));
        for (link, target) in [
            ("lib/greeting.js", "greet.js"),
            ("lib/deep/er/up.js", "../../greet.js"),
            ("shortcut", "lib/deep"),
        ] {
            let found = fs::read_link(destination.join(link)).unwrap();
            assert_eq!(found, Path::new(target), "{link}");
            assert!(destination.join(link).exists(), "{link}");
        }
        let mode = |name: &str| {
            let data = fs::metadata(destination.join(name)).unwrap();
            data.permissions().mode() & 0o777
        };
        assert_eq!(mode("bin/run.sh"), 0o755);
        assert_eq!(mode("main.js") & 0o111, 0);
    }
}

/// The files of the missing folder are left out and named, and the others are
/// extracted.
#[test]
fn an_asar_archive_without_the_folder_beside_it_extracts_the_rest() {
    let fixture = Fixture::new();
    let path = fixture.0.join("app.asar");
    fs::copy(sample("unpacked.asar"), &path).unwrap();
    let extracted = extract(&path, &fixture.0.join("out"), &[]);
    assert_eq!(extracted.status.code(), Some(11));
    let report: Value = serde_json::from_slice(&extracted.stdout).unwrap();
    let skipped = report["data"]["report"]["skipped"].as_array().unwrap();
    let paths: Vec<_> = skipped
        .iter()
        .filter(|entry| entry["reason"] != "link_not_created")
        .map(|entry| &entry["path"])
        .collect();
    assert_eq!(paths, ["native/addon.node", "native/data.bin"], "{report}");
    assert!(fixture.0.join("out/main.js").exists());
    assert!(!fixture.0.join("out/native/data.bin").exists());
    let info = cli("info", &path, &[]);
    let text = String::from_utf8_lossy(&info.stdout).into_owned();
    let expected = "Files beside the archive: 2, in “app.asar.unpacked”. 2 of them cannot be read";
    assert!(text.contains(expected), "{text}");
}

/// What the app's alert says too.
const BEFORE: &str = "“app.asar” belongs to an app. The app or the system can compare it with a stored checksum or signature, and ArcForge cannot update those. Keep a copy of the original file, so that you can put it back.";
const AFTER: &str = "“app.asar” belongs to an app. The app or the system can compare it with a stored checksum or signature, and ArcForge cannot update those. The app might not open after this change.";
const COPIED: &str = "“app.asar” belongs to an app. The app or the system can compare it with a stored checksum or signature, so the changed copy may not work in place of the original.";

/// What a command said on standard error while it went on. The rest of
/// `output` is that of a command that said nothing there.
fn notes(output: &mut Output) -> Vec<Value> {
    let text = String::from_utf8(std::mem::take(&mut output.stderr)).unwrap();
    text.lines()
        .map(|line| {
            let note: Value = serde_json::from_str(line).unwrap();
            assert_eq!(note["kind"], "note", "{line}");
            note["data"]["message"].clone()
        })
        .collect()
}

/// Every command that saves the archive says that the app may not open, and
/// goes on.
#[test]
fn a_change_of_an_asar_archive_warns_and_is_saved() {
    let fixture = Fixture::new();
    let path = fixture.0.join("app.asar");
    fs::copy(sample("app.asar"), &path).unwrap();
    let before = fs::read(&path).unwrap();
    let copy = fixture.0.join("copy.asar");
    let to_copy = ["--output", copy.to_str().unwrap()];

    // A review writes nothing and has the same warning.
    let id = entry_id(&path, "main.js");
    let rename = |more: &[&str]| {
        let entry = ["--entry", &id, "--name", "start.js"];
        cli("rename", &path, &[&entry[..], more].concat())
    };
    for (target, expected) in [(&["--in-place"][..], BEFORE), (&to_copy, COPIED)] {
        let review = rename(&[target, &["--dry-run"]].concat());
        let text = String::from_utf8(review.stdout).unwrap();
        assert!(review.status.success(), "{text}");
        assert!(text.contains(&format!("Warning: {expected}\n")), "{text}");
        assert!(review.stderr.is_empty());
    }
    let review = success(rename(&["--in-place", "--dry-run", "--json"]));
    assert_eq!(
        review["data"]["change_warning"],
        json!({
            "question": "The app might not open after this change",
            "detail": BEFORE,
            "replaced": AFTER,
            "copied": COPIED,
        })
    );
    assert_eq!(fs::read(&path).unwrap(), before);

    // To a new file: the original stays.
    let mut output = rename(&[&to_copy[..], &["--json"]].concat());
    assert_eq!(notes(&mut output), [COPIED]);
    let report = success(output);
    assert_eq!(report["data"]["post_commit_warnings"], json!([COPIED]));
    assert_eq!(fs::read(&path).unwrap(), before);
    entry_id(&copy, "start.js");
    let output = rename(&[&to_copy[..], &["--overwrite"]].concat());
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("Warning: {COPIED}\n")
    );

    // Over the original. `--output` can name it too.
    let itself = ["--output", path.to_str().unwrap(), "--overwrite"];
    for target in [&["--in-place"][..], &itself] {
        fs::write(&path, &before).unwrap();
        let output = rename(target);
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(output.status.success(), "{text}");
        assert!(text.contains("Retained data verified."), "{text}");
        assert!(!text.contains("Warning"), "{text}");
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            format!("Warning: {BEFORE}\n")
        );
        assert_eq!(fs::read(&path).unwrap(), fs::read(&copy).unwrap());

        fs::write(&path, &before).unwrap();
        let mut output = rename(&[target, &["--json"]].concat());
        assert_eq!(notes(&mut output), [BEFORE]);
        let report = success(output);
        assert_eq!(report["data"]["post_commit_warnings"], json!([AFTER]));
    }

    // Also when only warnings are wanted.
    let output = cli(
        "delete",
        &path,
        &["--quiet", "--include", "lib/", "--in-place"],
    );
    assert!(output.status.success() && output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("Warning: {BEFORE}\n")
    );
    let added = fixture.0.join("added.txt");
    fs::write(&added, "added").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["update", "--in-place", "--to", "new", "--"])
        .args([&path, &added])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("Warning: {BEFORE}\n")
    );
    let tested = success(cli("test", &path, &["--json"]));
    assert_eq!(tested["data"]["report"]["outcome"], "verified");
    let out = fixture.0.join("out");
    extract(&path, &out, &[]);
    assert_eq!(
        fs::read_to_string(out.join("new/added.txt")).unwrap(),
        "added"
    );
    assert!(!out.join("lib").exists());
}

/// The advice to keep a copy comes while the archive is as it was: here the
/// save meets a limit after it. A change that is refused needs no advice.
#[test]
fn the_warning_about_an_asar_archive_comes_before_the_save() {
    let fixture = Fixture::new();
    let path = fixture.0.join("app.asar");
    fs::copy(sample("app.asar"), &path).unwrap();
    let before = fs::read(&path).unwrap();
    let id = entry_id(&path, "main.js");
    let delete = |more: &[&str]| {
        let entry = ["--entry", &id, "--in-place"];
        cli("delete", &path, &[&entry[..], more].concat())
    };
    let output = delete(&["--max-entry-bytes", "1"]);
    assert!(!output.status.success());
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(
        text.starts_with(&format!("Warning: {BEFORE}\nerror: ")),
        "{text}"
    );
    let output = delete(&["--max-entry-bytes", "1", "--json"]);
    assert!(output.stdout.is_empty());
    let text = String::from_utf8(output.stderr).unwrap();
    let kinds: Vec<_> = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["kind"].clone())
        .collect();
    assert_eq!(kinds, ["note", "error"]);
    assert_eq!(fs::read(&path).unwrap(), before);

    let output = cli(
        "rename",
        &path,
        &["--entry", &id, "--name", "__proto__", "--in-place"],
    );
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.starts_with("error: "), "{text}");
}

/// Archives of old versions have no SHA-256, and the report says that nothing
/// was compared.
#[test]
fn a_save_says_which_kept_files_have_no_checksum() {
    let fixture = Fixture::new();
    let path = fixture.0.join("app.asar");
    fs::copy(sample("v3.0.asar"), &path).unwrap();
    let id = entry_id(&path, "main.js");
    let output = cli("delete", &path, &["--entry", &id, "--in-place"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains(
            " kept files were copied without a check, because the archive has no SHA-256 for them.\n"
        ),
        "{text}"
    );
    assert!(!text.contains("recovery record"), "{text}");
}

#[test]
fn a_file_beside_an_asar_archive_is_not_changed() {
    let fixture = Fixture::new();
    let path = fixture.0.join("app.asar");
    fs::copy(sample("unpacked.asar"), &path).unwrap();
    let native = fixture.0.join("app.asar.unpacked/native");
    fs::create_dir_all(&native).unwrap();
    for name in ["addon.node", "data.bin"] {
        fs::copy(
            sample("unpacked.asar.unpacked").join("native").join(name),
            native.join(name),
        )
        .unwrap();
    }
    let before = fs::read(&path).unwrap();
    let id = entry_id(&path, "native/addon.node");
    let output = cli("delete", &path, &["--json", "--entry", &id, "--in-place"]);
    assert!(!output.status.success());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("in the folder “app.asar.unpacked” beside it"),
        "{error}"
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(native.join("addon.node").exists());
}

/// An ASAR archive with this list. Its length is a multiple of 4.
fn built(folder: &Fixture, list: &str, data: &[u8]) -> PathBuf {
    let list = format!("{list}{}", " ".repeat(list.len().wrapping_neg() % 4));
    let length = u32::try_from(list.len()).unwrap();
    let words = [4, length + 8, length + 4, length].map(u32::to_le_bytes);
    let path = folder.0.join("built.asar");
    fs::write(
        &path,
        [words.as_flattened(), list.as_bytes(), data].concat(),
    )
    .unwrap();
    path
}

/// A wrong entry, a name twice and a name that is not Unicode do not close
/// the archive. The rest can be read, and a change says why it is refused.
#[test]
fn an_asar_archive_with_a_wrong_entry_is_read_and_not_changed() {
    let good = r#""b":{"size":1,"offset":"0"}"#;
    for (entry, shown, warning, reason, tested) in [
        (
            r#""a":{"size":1}"#,
            "a",
            "Damaged: the list does not say where the data of the file is.",
            "an entry of its list is damaged, and a save could not keep what belongs to it",
            10,
        ),
        (
            r#""a":{"files":{}},"a":{"size":1,"offset":"0"}"#,
            "a",
            "The list has another entry with this name before this one.",
            "its list has a name more than once in the same folder",
            11,
        ),
        (
            r#""a\ud800":{"size":1,"offset":"0"}"#,
            "a\u{fffd}",
            "The name in the list is not Unicode.",
            "its list has text that is not Unicode",
            11,
        ),
    ] {
        let fixture = Fixture::new();
        let path = built(
            &fixture,
            &format!(r#"{{"files":{{{entry},{good}}}}}"#),
            b"b",
        );
        let before = fs::read(&path).unwrap();
        let listed = success(cli("list", &path, &["--json"]));
        let entries = listed["data"]["entries"].as_array().unwrap();
        let paths: Vec<_> = entries
            .iter()
            .map(|entry| entry["name"]["display"].as_str().unwrap())
            .collect();
        assert_eq!(paths, [shown, "b"], "{listed}");
        let told = entries[0]["warnings"][0].as_str().unwrap();
        assert!(told.starts_with(warning), "{told}");
        let text = String::from_utf8(cli("info", &path, &[]).stdout).unwrap();
        let read_only =
            format!("Direct Mode: not available: This ASAR archive cannot be edited: {reason}");
        assert!(text.contains(&read_only), "{text}");
        assert_eq!(
            cli("test", &path, &[]).status.code(),
            Some(tested),
            "{entry}"
        );
        let id = entry_id(&path, "b");
        let one = fixture.0.join("one");
        success(extract(&path, &one, &["--entry", &id]));
        assert_eq!(fs::read(one.join("b")).unwrap(), b"b");

        let refused = cli("delete", &path, &["--entry", &id, "--in-place"]);
        assert_eq!(refused.status.code(), Some(4));
        let error = String::from_utf8(refused.stderr).unwrap();
        assert!(error.contains(reason), "{error}");
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}

/// The file has no contents on a disk that can keep it like this, and a dry
/// run does not read it.
#[test]
fn a_file_that_an_electron_app_would_not_find_is_a_warning() {
    let fixture = Fixture::new();
    let path = fixture.0.join("app.asar");
    fs::copy(sample("app.asar"), &path).unwrap();
    let large = fixture.0.join("large.bin");
    fs::File::create(&large).unwrap().set_len(1 << 31).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["update", "--in-place", "--dry-run", "--"])
        .args([&path, &large])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("Warning: “large.bin” is 2 GiB or larger. An Electron app will probably not find a file of this size in an ASAR archive.\n"),
        "{text}"
    );
}
