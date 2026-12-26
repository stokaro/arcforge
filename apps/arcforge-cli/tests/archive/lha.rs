//! LHA archives from the CLI (#998): files that LHA, LArc, PMarc, LHARK and
//! MacLHA packed, with what lhasa extracts from them.
use super::*;
use sha2::{Digest, Sha256};

fn lhasa_fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/lhasa-lha")
        .join(name)
}

/// The entries that tests/fixtures/lhasa-lha/manifest.txt records, as an
/// archive, a size, a SHA-256 and a path.
fn recorded() -> Vec<(String, u64, String, String)> {
    fs::read_to_string(lhasa_fixture("manifest.txt"))
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("entry "))
        .map(|line| {
            let mut fields = line.splitn(4, ' ');
            let mut next = || fields.next().unwrap().to_owned();
            (next(), next().parse().unwrap(), next(), next())
        })
        .collect()
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// CRC-16/ARC, which LHA has for each file.
fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |crc, byte| {
        (0..8).fold(crc ^ u16::from(*byte), |crc, _| {
            (crc >> 1) ^ if crc & 1 == 1 { 0xa001 } else { 0 }
        })
    })
}

/// A stored file under any method name, with a level 0 header.
fn member(method: &[u8; 5], name: &str, data: &[u8]) -> Vec<u8> {
    let length = u32::try_from(data.len()).unwrap().to_le_bytes();
    let mut header = method.to_vec();
    header.extend_from_slice(&length);
    header.extend_from_slice(&length);
    header.extend_from_slice(&[0, 0, 33, 40, 0x20, 0]);
    header.push(u8::try_from(name.len()).unwrap());
    header.extend_from_slice(name.as_bytes());
    header.extend_from_slice(&crc16(data).to_le_bytes());
    let sum = header.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte));
    let mut bytes = vec![u8::try_from(header.len()).unwrap(), sum];
    bytes.extend(header);
    bytes.extend_from_slice(data);
    bytes
}

#[test]
fn every_method_of_lha_extracts() {
    let items = recorded();
    let mut archives: Vec<&str> = items.iter().map(|item| item.0.as_str()).collect();
    archives.dedup();
    assert!(archives.len() > 12);
    for name in archives {
        let fixture = Fixture::new();
        let archive = lhasa_fixture(name);
        let info = success(cli("info", &archive, &["--json"]));
        assert_eq!(info["data"]["format"], "lha", "{info}");
        let passed = cli("test", &archive, &[]);
        assert!(passed.status.success(), "{name}");

        let destination = fixture.0.join("kept");
        // Windows cannot hold a name with a dot at its end.
        let options = ["--apple-double", "keep"];
        let report = success(extract(&archive, &destination, &options));
        let changed = report["data"]["report"]["changed_names"].as_array();
        for (_, size, digest, path) in items.iter().filter(|item| item.0 == name) {
            let written = changed
                .into_iter()
                .flatten()
                .find(|change| change["path"] == path.as_str())
                .map_or(path.as_str(), |change| change["written"].as_str().unwrap());
            let bytes = fs::read(destination.join(written)).unwrap();
            let found = (bytes.len() as u64, &sha256(&bytes));
            assert_eq!(found, (*size, digest), "{name}: {path}");
        }
    }
}

#[test]
fn a_file_in_a_method_that_is_not_read_is_named_and_the_others_extract() {
    let fixture = Fixture::new();
    let archive = fixture.0.join("mixed.lzh");
    let bytes = [
        member(b"-lh0-", "good.txt", b"good"),
        member(b"-lh2-", "other.txt", b"packed"),
        vec![0],
    ]
    .concat();
    fs::write(&archive, &bytes).unwrap();
    let listed = success(cli("list", &archive, &["--json"]));
    let entries = listed["data"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert!(
        entries[1]["warnings"][0]
            .as_str()
            .unwrap()
            .contains("-lh2-"),
        "{listed}"
    );
    let output = cli("test", &archive, &[]);
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("the LHA method -lh2-"), "{text}");

    let destination = fixture.0.join("out");
    let output = extract(&archive, &destination, &[]);
    assert_eq!(output.status.code(), Some(11));
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(fs::read(destination.join("good.txt")).unwrap(), b"good");
    assert!(!destination.join("other.txt").exists());
    assert!(text.contains("other.txt"), "{text}");
    assert_eq!(fs::read(&archive).unwrap(), bytes);
}

/// A damaged file is named and left out, and the others are extracted (#1061).
/// A file that was there before stays.
#[test]
fn a_damaged_file_is_left_out_and_the_others_extract() {
    let fixture = Fixture::new();
    let archive = fixture.0.join("damaged.lzh");
    let mut damaged = member(b"-lh0-", "bad.txt", b"packed");
    let last = damaged.len() - 1;
    damaged[last] ^= 1;
    let bytes = [
        member(b"-lh0-", "first.txt", b"first"),
        damaged,
        member(b"-lh0-", "last.txt", b"last"),
        vec![0],
    ]
    .concat();
    fs::write(&archive, &bytes).unwrap();
    let listed = success(cli("list", &archive, &["--json"]));
    assert_eq!(listed["data"]["entries"].as_array().unwrap().len(), 3);
    let tested = cli("test", &archive, &[]);
    assert_eq!(tested.status.code(), Some(10), "{tested:?}");

    let new = fixture.0.join("new");
    let output = extract(&archive, &new, &[]);
    assert_eq!(output.status.code(), Some(11), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let report = &report["data"]["report"];
    assert_eq!(report["status"], "completed", "{report}");
    assert_eq!(report["skipped"].as_array().unwrap().len(), 1, "{report}");
    assert_eq!(report["skipped"][0]["path"], "bad.txt", "{report}");
    assert_eq!(report["skipped"][0]["reason"], "damaged", "{report}");
    assert_eq!(fs::read(new.join("first.txt")).unwrap(), b"first");
    assert_eq!(fs::read(new.join("last.txt")).unwrap(), b"last");
    assert!(!new.join("bad.txt").exists());

    let there = fixture.0.join("there");
    fs::create_dir(&there).unwrap();
    fs::write(there.join("bad.txt"), b"mine").unwrap();
    let into = there.to_str().unwrap();
    let options = ["--into", into, "--if-exists", "replace"];
    let output = cli("extract", &archive, &options);
    assert_eq!(output.status.code(), Some(11), "{output:?}");
    let text = String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned();
    for line in [
        "“bad.txt” is damaged and was left out: ",
        "Completed entries: 2 of 3\n",
    ] {
        assert!(text.contains(line), "{text}");
    }
    assert_eq!(fs::read(there.join("bad.txt")).unwrap(), b"mine");
    assert_eq!(fs::read_dir(&there).unwrap().count(), 3);
}

#[test]
fn a_name_that_leaves_the_folder_is_not_written() {
    let fixture = Fixture::new();
    let destination = fixture.0.join("out");
    let archive = lhasa_fixture("parent-path.lzh");
    let failure = archive_failure(extract(&archive, &destination, &["--names", "stop"]));
    assert_eq!(failure["data"]["error"]["kind"], "unsafe_entry_path");
    assert!(!destination.exists());
    let report = left_out(extract(&archive, &destination, &[]));
    assert_eq!(report["skipped"][0]["reason"], "unsafe_path");
    assert!(!fixture.0.join("evil1.txt").exists());
}

/// The resource fork as macOS itself reads it from the extracted file.
#[cfg(target_os = "macos")]
#[test]
fn a_file_of_maclha_has_its_resource_fork_on_macos() {
    let (data, resource) = (b"123456789".as_slice(), [7; 300]);
    let mut file = vec![0; 128];
    file[1] = 7;
    file[2..9].copy_from_slice(b"Read Me");
    file[65..73].copy_from_slice(b"TEXTttxt");
    file[86] = 9;
    file[89..91].copy_from_slice(&300_u16.to_be_bytes());
    for fork in [data, &resource] {
        file.extend_from_slice(fork);
        file.resize(file.len().next_multiple_of(128), 0);
    }
    let fixture = Fixture::new();
    let archive = fixture.0.join("mac.lzh");
    let bytes = [member(b"-lh0-", "Read Me", &file), vec![0]].concat();
    fs::write(&archive, bytes).unwrap();
    let destination = fixture.0.join("applied");
    success(extract(&archive, &destination, &[]));
    let path = destination.join("Read Me");
    assert_eq!(fs::read(&path).unwrap(), data);
    assert_eq!(fs::read(path.join("..namedfork/rsrc")).unwrap(), resource);
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
}
