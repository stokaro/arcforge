//! ACE archives (#1052) from the CLI, against the files that ACE unpacked.
use super::arj_chm::{extracts_as_recorded, old_fixture, recorded, sha256};
use super::*;

#[test]
fn ace_archives_list_test_and_extract_what_was_packed() {
    for (name, method) in [("blocks.ace", "ace2"), ("solid.ace", "ace2")] {
        let path = old_fixture("ace", name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], "ace", "{info}");
        let listed = cli("list", &path, &[]);
        let text = String::from_utf8_lossy(&listed.stdout).into_owned();
        assert!(text.contains(method), "{text}");
        let tested = cli("test", &path, &[]);
        let text = String::from_utf8_lossy(&tested.stdout).into_owned();
        assert!(tested.status.success(), "{text}");
        extracts_as_recorded("ace", name);
    }
}

#[test]
fn ace_files_with_a_password_need_the_right_one() {
    let fixture = Fixture::new();
    let path = old_fixture("ace", "locked.ace");
    let run = |command: &str, flags: &[&str], input: &str| {
        super::passwords::archive_command(command, &path, flags, input)
    };
    let none = run("preview", &["--entry", "0"], "");
    let message = String::from_utf8(none.stderr).unwrap();
    assert_eq!(none.status.code(), Some(15), "{message}");
    assert!(message.contains("--password-stdin"), "{message}");
    // The file without a password is read.
    let open = run("preview", &["--entry", "2"], "");
    assert!(open.status.success(), "{open:?}");
    let wrong = run("preview", &["--entry", "0", "--password-stdin"], "wrong\n");
    assert_eq!(wrong.status.code(), Some(14));
    assert!(wrong.stdout.is_empty(), "a wrong password gives no data");

    let out = fixture.0.join("out");
    let flags = ["--password-stdin", "--output", out.to_str().unwrap()];
    // A wrong password stops the extraction, as damage does not.
    let wrong = run("extract", &flags, "wrong\n");
    let message = String::from_utf8(wrong.stderr).unwrap();
    assert_eq!(wrong.status.code(), Some(4), "{message}");
    assert!(message.contains("the password is wrong"), "{message}");
    fs::remove_dir_all(&out).unwrap();
    let done = run("extract", &flags, "secret\n");
    assert!(done.status.success(), "{done:?}");
    for (size, digest, file) in recorded("ace", "locked.ace") {
        let bytes = fs::read(out.join(&file)).unwrap();
        assert_eq!((bytes.len() as u64, sha256(&bytes)), (size, digest));
    }
}

#[test]
fn ace_volumes_open_as_one_archive() {
    for name in ["parts.ace", "parts.c00", "parts.c01"] {
        let path = old_fixture("ace", name);
        let tested = success(cli("test", &path, &["--json"]));
        assert_eq!(tested["data"]["report"]["verified"], 3, "{tested}");
        let fixture = Fixture::new();
        let destination = fixture.0.join("out");
        success(extract(&path, &destination, &[]));
        for (size, digest, file) in recorded("ace", "parts.ace") {
            let bytes = fs::read(destination.join(&file)).unwrap();
            assert_eq!((bytes.len() as u64, sha256(&bytes)), (size, digest));
        }
    }

    // Without the second volume, the files that are whole are read.
    let fixture = Fixture::new();
    for name in ["parts.ace", "parts.c01"] {
        fs::copy(old_fixture("ace", name), fixture.0.join(name)).unwrap();
    }
    let path = fixture.0.join("parts.ace");
    let listed = success(cli("list", &path, &["--json"])).to_string();
    assert!(listed.contains("“parts.c00” is missing"), "{listed}");
    let shown = cli("preview", &path, &["--entry", "0"]);
    assert!(shown.status.success(), "{shown:?}");
    let tested = cli("test", &path, &[]);
    assert_eq!(tested.status.code(), Some(10), "{tested:?}");
    let given = format!("parts.c00={}", old_fixture("ace", "parts.c00").display());
    let tested = success(cli("test", &path, &["--json", "--sidecar", &given]));
    assert_eq!(tested["data"]["report"]["verified"], 3, "{tested}");
}

/// The flaw of the old library: a name with a drive or `..` in it.
#[test]
fn ace_names_do_not_lead_out_of_the_folder() {
    let fixture = Fixture::new();
    let whole = fs::read(old_fixture("ace", "solid.ace")).unwrap();
    let at = whole
        .windows(9)
        .position(|name| name == b"FIRST.TXT")
        .unwrap();
    // The CRC and the size of a header, and what the name is after in it.
    let start = at - 35;
    let size = usize::from(u16::from_le_bytes([whole[start + 2], whole[start + 3]]));
    for (name, written) in [
        (b"..\\AB.TXT", None),
        (b"C:\\AB.TXT", Some("AB.TXT")),
        (b"C:AB1.TXT", Some("C:AB1.TXT")),
        (b"\\\\A\\B.TXT", Some("A/B.TXT")),
    ] {
        let mut bytes = whole.clone();
        bytes[at..at + 9].copy_from_slice(name);
        let crc = !super::nested::crc32(&bytes[start + 4..start + 4 + size]) as u16;
        bytes[start..start + 2].copy_from_slice(&crc.to_le_bytes());
        let path = fixture.0.join("bad.ace");
        fs::write(&path, bytes).unwrap();
        let out = fixture.0.join("deep/out");
        fs::create_dir_all(fixture.0.join("deep")).unwrap();
        let output = extract(&path, &out, &[]);
        if let Some(written) = written {
            success(output);
            let written = if cfg!(windows) {
                written.replace(':', "_")
            } else {
                written.to_owned()
            };
            assert!(out.join(&written).is_file(), "{written}");
        } else {
            let report = left_out(output);
            assert_eq!(report["skipped"][0]["reason"], "unsafe_path");
        }
        // The strict extraction writes nothing at all. `C:AB1.TXT` is an
        // ordinary name on Linux and macOS.
        if cfg!(windows) || name != b"C:AB1.TXT" {
            let strict = fixture.0.join("deep/strict");
            let refused = archive_failure(extract(&path, &strict, &["--names", "stop"]));
            assert_eq!(refused["data"]["error"]["kind"], "unsafe_entry_path");
            assert!(!strict.exists());
        }
        assert_eq!(fs::read_dir(fixture.0.join("deep")).unwrap().count(), 1);
        let _ = fs::remove_dir_all(fixture.0.join("deep"));
    }
}
