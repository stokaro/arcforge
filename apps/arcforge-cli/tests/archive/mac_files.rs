//! Classic Mac files from the CLI (#984): the one file inside with the forks
//! that the tools of macOS decoded.
use super::*;
use sha2::{Digest, Sha256};

fn mac_fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/mac-files")
        .join(name)
}

/// The size, SHA-256 and path of each item that
/// tests/fixtures/mac-files/manifest.txt records for `fixture`.
fn recorded(fixture: &str) -> Vec<(u64, String, String)> {
    fs::read_to_string(mac_fixture("manifest.txt"))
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

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn an_envelope_extracts_its_file_and_keeps_the_metadata_on_request() {
    for (name, format) in [
        ("binhex.hqx", "binhex"),
        ("macbinary2.bin", "macbinary"),
        ("applesingle.as", "applesingle"),
        ("appledouble.ad", "appledouble"),
    ] {
        let fixture = Fixture::new();
        let envelope = fixture.0.join(name);
        fs::copy(mac_fixture(name), &envelope).unwrap();
        let info = success(cli("info", &envelope, &["--json"]));
        assert_eq!(info["data"]["format"], format, "{info}");

        let items = recorded(name);
        assert_eq!(items.len(), 2 - usize::from(name == "appledouble.ad"));
        let destination = fixture.0.join("kept");
        success(extract(
            &envelope,
            &destination,
            &["--apple-double", "keep"],
        ));
        for (size, digest, path) in &items {
            let bytes = fs::read(destination.join(path)).unwrap();
            assert_eq!((bytes.len() as u64, &sha256(&bytes)), (*size, digest));
        }
        assert_eq!(fs::read_dir(&destination).unwrap().count(), items.len());
    }
}

/// The resource fork as macOS itself reads it from the extracted file.
#[cfg(target_os = "macos")]
#[test]
fn an_extracted_file_has_its_resource_fork_on_macos() {
    let manifest = fs::read_to_string(mac_fixture("manifest.txt")).unwrap();
    let fork = manifest
        .lines()
        .find_map(|line| line.strip_prefix("fork resource "))
        .unwrap();
    for name in ["binhex.hqx", "macbinary1.bin", "applesingle.as"] {
        let fixture = Fixture::new();
        let destination = fixture.0.join("applied");
        success(extract(&mac_fixture(name), &destination, &[]));
        let path = destination.join(&recorded(name)[0].2);
        let resource = fs::read(path.join("..namedfork/rsrc")).unwrap();
        assert_eq!(format!("{} {}", resource.len(), sha256(&resource)), fork);
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
    }
}

#[test]
fn a_damaged_binhex_fork_fails_the_test_and_a_whole_one_passes() {
    let fixture = Fixture::new();
    let passed = cli("test", &mac_fixture("binhex.hqx"), &[]);
    let text = String::from_utf8_lossy(&passed.stdout).into_owned();
    assert!(passed.status.success(), "{text}");
    assert!(!text.contains("Unsupported"), "{text}");

    let mut bytes = fs::read(mac_fixture("binhex.hqx")).unwrap();
    // A character of the resource fork, near the end of the text.
    let at = bytes.len() - 40;
    bytes[at] = if bytes[at] == b'!' { b'"' } else { b'!' };
    let damaged = fixture.0.join("damaged.hqx");
    fs::write(&damaged, bytes).unwrap();
    let failed = cli("test", &damaged, &[]);
    let text = String::from_utf8_lossy(&failed.stdout).into_owned();
    assert!(!failed.status.success(), "{text}");
    assert!(text.contains("checksum"), "{text}");
}
