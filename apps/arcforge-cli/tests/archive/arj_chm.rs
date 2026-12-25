//! ARJ archives (#994) and CHM help files (#995) from the CLI, against the
//! files that were packed.
use super::*;
use sha2::{Digest, Sha256};

pub(super) fn old_fixture(folder: &str, name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(folder)
        .join(name)
}

/// The size, SHA-256 and path of each file that the manifest of `folder`
/// records for `fixture`.
pub(super) fn recorded(folder: &str, fixture: &str) -> Vec<(u64, String, String)> {
    fs::read_to_string(old_fixture(folder, "manifest.txt"))
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix(&format!("entry {fixture} ")))
        .map(|line| {
            let mut fields = line.splitn(3, ' ');
            let mut next = || fields.next().unwrap().to_owned();
            (next().parse().unwrap(), next(), next())
        })
        .collect()
}

pub(super) fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Windows creates symbolic links only in Developer Mode or with a privilege.
/// Without them the links are left out, and the report names them.
pub(super) fn only_links_missing(output: &Output) {
    let report: Value = serde_json::from_slice(&output.stdout).expect("a report");
    let skipped = report["data"]["report"]["skipped"].as_array().unwrap();
    let left_out = |entry: &Value| cfg!(windows) && entry["reason"] == "link_not_created";
    assert!(skipped.iter().all(left_out), "{report}");
    let expected = if skipped.is_empty() { 0 } else { 11 };
    assert_eq!(output.status.code(), Some(expected), "{report}");
}

/// Extract `archive` and compare every file with the manifest.
pub(super) fn extracts_as_recorded(folder: &str, name: &str) {
    let fixture = Fixture::new();
    let destination = fixture.0.join("out");
    only_links_missing(&extract(&old_fixture(folder, name), &destination, &[]));
    let files = recorded(folder, name);
    assert!(!files.is_empty(), "{name}");
    for (size, digest, path) in files {
        let bytes = fs::read(destination.join(&path)).unwrap();
        assert_eq!(
            (bytes.len() as u64, sha256(&bytes)),
            (size, digest),
            "{path}"
        );
    }
}

#[test]
fn arj_archives_list_test_and_extract_what_was_packed() {
    for (name, method) in [
        ("method1.arj", "arj1"),
        ("method2.arj", "arj2"),
        ("method3.arj", "arj3"),
        ("method4.arj", "arj4"),
    ] {
        let path = old_fixture("arj", name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "arj", "{info}");
        let listed = cli("list", &path, &[]);
        let text = String::from_utf8_lossy(&listed.stdout).into_owned();
        assert!(text.contains(method) && text.contains("text.txt"), "{text}");
        let tested = cli("test", &path, &[]);
        let text = String::from_utf8_lossy(&tested.stdout).into_owned();
        assert!(tested.status.success(), "{text}");
        extracts_as_recorded("arj", name);
    }
}

/// A garbled ARJ file and an ARC file with a password take it from standard
/// input, as every other format does.
#[test]
fn arj_and_arc_files_with_a_password_need_the_right_one() {
    for (folder, name, encrypted, missing, hint) in [
        (
            "arj",
            "garbled.arj",
            "text.txt",
            15,
            "is encrypted and needs a password",
        ),
        (
            "arc",
            "garbled.arc",
            "mixed.txt",
            4,
            "is damaged or has a password",
        ),
    ] {
        let fixture = Fixture::new();
        let path = old_fixture(folder, name);
        let read = |flags: &[&str], input: &str| {
            let flags = [&["--entry", "0"], flags].concat();
            super::passwords::archive_command("preview", &path, &flags, input)
        };
        let listed = success(cli("list", &path, &["--json"]));
        let first = &listed["data"]["entries"][0]["name"]["display"];
        assert_eq!(first, encrypted, "{listed}");

        let none = read(&[], "");
        let message = String::from_utf8(none.stderr).unwrap();
        assert_eq!(none.status.code(), Some(missing), "{message}");
        assert!(message.contains(hint), "{message}");
        assert!(message.contains("--password-stdin"), "{message}");
        let wrong = read(&["--password-stdin"], "wrong\n");
        assert_eq!(wrong.status.code(), Some(14));
        assert!(wrong.stdout.is_empty(), "a wrong password gives no data");

        let out = fixture.0.join("wrong");
        let refused = super::passwords::archive_command(
            "extract",
            &path,
            &["--password-stdin", "--output", out.to_str().unwrap()],
            "wrong\n",
        );
        // As for 7z, the data shows that the password is wrong.
        assert_eq!(refused.status.code(), Some(4), "{refused:?}");
        let message = String::from_utf8(refused.stderr).unwrap();
        assert!(message.contains("the password is wrong"), "{message}");
        assert_eq!(fs::metadata(out.join(encrypted)).unwrap().len(), 0);

        let tested = super::passwords::archive_command(
            "test",
            &path,
            &["--json", "--password-stdin"],
            "secret\n",
        );
        let tested = success(tested);
        assert_eq!(tested["data"]["report"]["damaged"], 0, "{tested}");
        let out = fixture.0.join("out");
        let done = super::passwords::archive_command(
            "extract",
            &path,
            &["--password-stdin", "--output", out.to_str().unwrap()],
            "secret\n",
        );
        assert!(done.status.success(), "{done:?}");
        for (size, digest, file) in recorded(folder, name) {
            let bytes = fs::read(out.join(&file)).unwrap();
            assert_eq!((bytes.len() as u64, sha256(&bytes)), (size, digest));
        }
    }
}

/// A set (#1050) opens from any of its volumes, and a missing one is named.
/// The archive in a self-extracting file (#1051) opens by itself, and the
/// view of the program with `--open-as`.
#[test]
fn an_old_archive_after_a_program_opens_without_running_it() {
    let folder = Fixture::new();
    // A DOS program of 600 bytes.
    let mut program = vec![0x90_u8; 600];
    program[..6].copy_from_slice(b"MZ\x58\0\x02\0");
    for (fixture, format) in [
        ("arj/method1.arj", "ARJ"),
        ("arc/crunched.arc", "ARC"),
        ("lhasa-lha/lh1.lzh", "LHA"),
        ("ace/solid.ace", "ACE"),
    ] {
        let (kind, name) = fixture.split_once('/').unwrap();
        let archive = old_fixture(kind, name);
        let path = folder.0.join(format!("{format}.EXE"));
        fs::write(
            &path,
            [program.clone(), fs::read(&archive).unwrap()].concat(),
        )
        .unwrap();
        let info = cli("info", &path, &[]);
        assert!(info.status.success(), "{fixture}");
        let text = String::from_utf8_lossy(&info.stdout);
        assert!(text.contains(&format!("Format: {format}")), "{text}");
        assert!(text.contains("Archive starts at: byte 600"), "{text}");
        let (whole, alone) = (folder.0.join(kind), folder.0.join(format!("{kind}-alone")));
        success(extract(&path, &whole, &[]));
        success(extract(&archive, &alone, &[]));
        for item in fs::read_dir(&alone).unwrap() {
            let item = item.unwrap();
            if item.file_type().unwrap().is_dir() {
                assert!(whole.join(item.file_name()).is_dir(), "{fixture}");
                continue;
            }
            assert_eq!(
                fs::read(whole.join(item.file_name())).unwrap(),
                fs::read(item.path()).unwrap(),
                "{fixture}"
            );
        }
        assert!(cli("test", &path, &[]).status.success(), "{fixture}");
    }
}

#[test]
fn arj_volumes_open_as_one_archive() {
    let names = ["parts.arj", "parts.a01", "parts.a02"];
    for name in names {
        let path = old_fixture("arj", name);
        let listed = success(cli("list", &path, &["--json"]));
        assert_eq!(listed["data"]["entries"].as_array().unwrap().len(), 4);
        let tested = success(cli("test", &path, &["--json"]));
        assert_eq!(tested["data"]["report"]["verified"], 4, "{tested}");
        let fixture = Fixture::new();
        let destination = fixture.0.join("out");
        success(extract(&path, &destination, &[]));
        for (size, digest, file) in recorded("arj", "parts.arj") {
            let bytes = fs::read(destination.join(&file)).unwrap();
            assert_eq!((bytes.len() as u64, sha256(&bytes)), (size, digest));
        }
    }

    // Without the second volume, the files that are whole are read.
    let fixture = Fixture::new();
    for name in ["parts.arj", "parts.a02"] {
        fs::copy(old_fixture("arj", name), fixture.0.join(name)).unwrap();
    }
    let path = fixture.0.join("parts.arj");
    let listed = success(cli("list", &path, &["--json"])).to_string();
    assert!(listed.contains("“parts.a01” is missing"), "{listed}");
    let shown = cli("preview", &path, &["--entry", "0"]);
    assert!(shown.status.success(), "{shown:?}");
    let tested = cli("test", &path, &[]);
    assert_eq!(tested.status.code(), Some(10), "{tested:?}");
    let text = String::from_utf8_lossy(&tested.stdout).into_owned();
    assert!(text.contains("Damaged: “parts.a01” is missing."), "{text}");
    // It can be somewhere else.
    let other = Fixture::new();
    let moved = other.0.join("second");
    fs::copy(old_fixture("arj", "parts.a01"), &moved).unwrap();
    let given = format!("parts.a01={}", moved.display());
    let tested = success(cli("test", &path, &["--json", "--sidecar", &given]));
    assert_eq!(tested["data"]["report"]["verified"], 4, "{tested}");

    // With no whole file, the missing volume is asked for.
    let path = fixture.0.join("volume.arj");
    fs::copy(old_fixture("arj", "volume.arj"), &path).unwrap();
    let refused = cli("list", &path, &["--json"]);
    assert!(!refused.status.success());
    let text = String::from_utf8_lossy(&refused.stdout).into_owned()
        + &String::from_utf8_lossy(&refused.stderr);
    assert!(
        text.contains("\"missing_sidecar\"") && text.contains("volume.a01"),
        "{text}"
    );
}

#[test]
fn chm_files_list_test_and_extract_what_was_packed() {
    let path = old_fixture("chm", "pages.chm");
    let info = cli("info", &path, &[]);
    let text = String::from_utf8_lossy(&info.stdout).into_owned();
    assert!(
        text.contains("Pages") && text.contains("index.html"),
        "{text}"
    );
    let listed = success(cli("list", &path, &["--json"]));
    let entries = listed["data"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 5, "{listed}");
    assert!(!listed.to_string().contains("::DataSpace"), "{listed}");
    // The format has no checksum, and the report must not say otherwise.
    let tested = cli("test", &path, &[]);
    let text = String::from_utf8_lossy(&tested.stdout).into_owned();
    assert!(text.contains("no checksum"), "{text}");
    extracts_as_recorded("chm", "pages.chm");
}
