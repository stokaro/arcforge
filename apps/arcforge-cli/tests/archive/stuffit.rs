//! StuffIt archives from the CLI (#993): the files that StuffIt packed, with
//! the forks that another program decoded.
use super::*;
use sha2::{Digest, Sha256};

fn stuffit_fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/stuffit")
        .join(name)
}

/// The lines of tests/fixtures/stuffit/manifest.txt that start with `kind`,
/// as a size, a SHA-256 and a path.
fn recorded(kind: &str) -> Vec<(u64, String, String)> {
    fs::read_to_string(stuffit_fixture("manifest.txt"))
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix(&format!("{kind} ")))
        .map(|line| {
            let mut fields = line.splitn(3, ' ');
            let mut next = || fields.next().unwrap().to_owned();
            (next().parse().unwrap(), next(), next())
        })
        .collect()
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn a_stuffit_archive_extracts_its_files_and_keeps_the_metadata_on_request() {
    for name in ["classic.sit", "stuffit5.sit", "stuffit5-windows.sit"] {
        let fixture = Fixture::new();
        let archive = stuffit_fixture(name);
        let info = success(cli("info", &archive, &["--json"]));
        assert_eq!(info["data"]["format"], "stuffit", "{info}");
        let passed = cli("test", &archive, &[]);
        assert!(passed.status.success(), "{name}");

        let items = recorded(&format!("entry {name}"));
        assert!(!items.is_empty());
        let destination = fixture.0.join("kept");
        success(extract(&archive, &destination, &["--apple-double", "keep"]));
        for (size, digest, path) in &items {
            let bytes = fs::read(destination.join(path)).unwrap();
            let found = (bytes.len() as u64, &sha256(&bytes));
            assert_eq!(found, (*size, digest), "{name}: {path}");
        }
    }
}

/// The resource forks as macOS itself reads them from the extracted files.
#[cfg(target_os = "macos")]
#[test]
fn files_from_stuffit_have_their_resource_forks_on_macos() {
    for name in ["classic.sit", "stuffit5.sit"] {
        let fixture = Fixture::new();
        let destination = fixture.0.join("applied");
        success(extract(&stuffit_fixture(name), &destination, &[]));
        for (size, digest, path) in recorded("fork resource") {
            let file = destination.join(&path).join("..namedfork/rsrc");
            let bytes = fs::read(file).unwrap_or_default();
            let found = (bytes.len() as u64, sha256(&bytes));
            assert_eq!(found, (size, digest), "{name}: {path}");
        }
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 6);
    }
}

#[test]
fn a_fork_that_cannot_be_read_is_named_by_the_test() {
    let output = cli("test", &stuffit_fixture("classic-password.sit"), &[]);
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("data fork is encrypted"), "{text}");
    assert!(text.contains("resource fork is encrypted"), "{text}");

    let fixture = Fixture::new();
    let mut bytes = fs::read(stuffit_fixture("classic.sit")).unwrap();
    // A byte of the last fork in the archive.
    let at = bytes.len() - 4;
    bytes[at] ^= 1;
    let damaged = fixture.0.join("damaged.sit");
    fs::write(&damaged, bytes).unwrap();
    let output = cli("test", &damaged, &[]);
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(!output.status.success(), "{text}");
    assert!(
        text.contains("fork does not match its StuffIt checksum"),
        "{text}"
    );
}

#[test]
fn stuffit_x_is_named_and_not_opened() {
    let fixture = Fixture::new();
    let archive = fixture.0.join("a.sitx");
    fs::write(&archive, b"StuffIt!\0\0\0\0\0\0\0\0").unwrap();
    let output = cli("list", &archive, &[]);
    assert!(!output.status.success());
    let text = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(text.contains("StuffIt X"), "{text}");
}
