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
