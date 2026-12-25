//! Saved mail from the CLI (#109): the same parts the desktop lists, read
//! and extracted with the bytes Python's email package decoded.
use super::*;
use sha2::{Digest, Sha256};

fn mail_fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/mail")
        .join(name)
}

/// The size and SHA-256 that tests/fixtures/mail/manifest.txt records for
/// MIME part `number` of `fixture`.
fn recorded(fixture: &str, number: &str) -> (u64, String) {
    let manifest = fs::read_to_string(mail_fixture("manifest.txt")).unwrap();
    let line = manifest
        .lines()
        .find(|line| line.starts_with(&format!("{fixture} {number} ")))
        .unwrap();
    let fields: Vec<&str> = line.split(' ').collect();
    (fields[2].parse().unwrap(), fields[3].to_owned())
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn a_saved_message_lists_and_extracts_its_parts_with_decoded_names() {
    let fixture = Fixture::new();
    let message = fixture.0.join("unicode.eml");
    fs::copy(mail_fixture("unicode.eml"), &message).unwrap();
    let listing = success(cli("list", &message, &["--json"]));
    let names: Vec<&str> = listing["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"]["display"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "Message.txt",
            "Message.html",
            "Отчёт.pdf",
            "image.png",
            "image (2).png",
            "IMAGE (3).PNG",
            "Пример.txt",
        ]
    );
    let info = success(cli("info", &message, &["--json"]));
    assert_eq!(info["data"]["format"], "eml", "{info}");

    let destination = fixture.0.join("parts");
    success(extract(&message, &destination, &[]));
    for (name, number) in [
        ("Message.txt", "1.1"),
        ("Отчёт.pdf", "2"),
        ("image (2).png", "4"),
        ("IMAGE (3).PNG", "5"),
        ("Пример.txt", "6"),
    ] {
        let bytes = fs::read(destination.join(name)).unwrap();
        let (size, hash) = recorded("unicode.eml", number);
        assert_eq!(bytes.len() as u64, size, "{name}");
        assert_eq!(sha256(&bytes), hash, "{name}");
    }
    // The source is left as it was.
    assert_eq!(
        fs::read(&message).unwrap(),
        fs::read(mail_fixture("unicode.eml")).unwrap()
    );
}

#[test]
fn a_mailbox_and_a_winmail_dat_open_from_the_cli() {
    let fixture = Fixture::new();
    let mailbox = fixture.0.join("saved.mbox");
    fs::copy(mail_fixture("mailbox.mbox"), &mailbox).unwrap();
    let listing = success(cli("list", &mailbox, &["--json"]));
    assert_eq!(listing["data"]["entries"].as_array().unwrap().len(), 7);
    let destination = fixture.0.join("box");
    success(extract(&mailbox, &destination, &[]));
    let report = fs::read(destination.join("0002 Second — with a file/report.pdf")).unwrap();
    let (size, hash) = recorded("mailbox.mbox", "2:2");
    assert_eq!((report.len() as u64, sha256(&report)), (size, hash));

    let winmail = fixture.0.join("winmail.dat");
    fs::copy(mail_fixture("winmail.dat"), &winmail).unwrap();
    let info = success(cli("info", &winmail, &["--json"]));
    assert_eq!(info["data"]["format"], "tnef", "{info}");
    let destination = fixture.0.join("winmail");
    success(extract(&winmail, &destination, &[]));
    assert_eq!(
        fs::read(destination.join("Quarterly report – final.txt")).unwrap(),
        b"Quarterly report\r\n".repeat(40)
    );
}

/// #1044: what is damaged is named, everything else is written, and the exit
/// code says that something is missing.
#[test]
fn a_damaged_base_of_the_bat_gives_the_other_messages() {
    let base = fs::read(mail_fixture("../thebat/messages.tbb")).unwrap();
    let fixture = Fixture::new();
    let path = fixture.0.join("messages.tbb");
    fs::write(&path, &base).unwrap();
    success(extract(&path, &fixture.0.join("whole"), &[]));
    let info = String::from_utf8_lossy(&cli("info", &path, &[]).stdout).into_owned();
    assert!(info.contains("Deleted messages: 1. "), "{info}");
    // The second record starts where the first message ends.
    let mut damaged = base;
    let second = 3128 + 184;
    assert_eq!(damaged[second..second + 4], 0x1970_0921_u32.to_le_bytes());
    damaged[second] ^= 1;
    fs::write(&path, &damaged).unwrap();
    let out = fixture.0.join("out");
    let output = extract(&path, &out, &[]);
    assert_eq!(output.status.code(), Some(11));
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(text.contains("Unreadable data at 3312"), "{text}");
    assert!(out.join("0001 Plan.eml").exists());
    let after = fs::read(out.join("0002 Отчёт.eml")).unwrap();
    assert_eq!(after, damaged[3492..3492 + 311]);
}
