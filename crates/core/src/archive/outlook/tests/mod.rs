//! Outlook stores: the fixtures, and copies of them with parts that no
//! writer makes, such as a folder inside itself or a list with wrong sizes.

use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

use super::database::{Cache, Database, HEADER, Header, Node, checksum, u16_at};
use super::store::tag;
use crate::archive::members::test_support::{
    Folder, cancel_inside, change_bytes, copy, detail, entry, names, open_with, opened, read,
    refused, test,
};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::builtin_registry;
use crate::archive::source::HostFile;
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryVerdict, FilenameChoice,
    FilenameEncoding, FilenamePolicy, NameProvenance, NameState, StreamLimits, TestOutcome,
};

mod damage;
mod export;
mod pages;
mod rtf;

pub(in crate::archive) fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/outlook")
        .join(name)
}

fn bytes(name: &str) -> Vec<u8> {
    std::fs::read(fixture(name)).unwrap()
}

fn direct(name: &str) -> ArchiveSnapshot {
    open_with(&fixture(name), &ArchiveLimits::default())
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn text(snapshot: &ArchiveSnapshot, name: &str) -> String {
    String::from_utf8(read(snapshot, entry(snapshot, name).id).unwrap()).unwrap()
}

/// The files of the store are those that the manifest records for it.
fn holds_what_is_recorded(name: &str) {
    let snapshot = direct(name);
    let manifest = std::fs::read_to_string(fixture("manifest.txt")).unwrap();
    let hash = format!("{:x}", Sha256::digest(bytes(name)));
    assert!(
        manifest.contains(&format!("file {name} {hash}\n")),
        "{name}"
    );
    let recorded: Vec<String> = manifest
        .lines()
        .filter_map(|line| {
            let (kind, rest) = line.split_once(' ')?;
            let rest = rest.strip_prefix(name)?.strip_prefix(' ')?;
            matches!(kind, "entry" | "folder").then(|| rest.to_owned())
        })
        .collect();
    let found: Vec<String> = snapshot
        .entries
        .iter()
        .zip(names(&snapshot))
        .map(|(entry, shown)| {
            if entry.is_directory {
                return shown;
            }
            let bytes = read(&snapshot, entry.id).unwrap();
            assert!(
                entry
                    .container
                    .size
                    .is_none_or(|size| size == bytes.len() as u64),
                "{shown}"
            );
            format!("{} {:x} {shown}", bytes.len(), Sha256::digest(&bytes))
        })
        .collect();
    assert!(!recorded.is_empty(), "{name}");
    assert_eq!(found, recorded, "{name}");
    let report = test(&snapshot);
    assert!(
        matches!(report.outcome, TestOutcome::Verified),
        "{report:?}"
    );
}

#[test]
fn stores_hold_what_another_reader_finds() {
    for (name, format, encoding) in [
        ("unicode-permute.pst", "pst", "Compressible"),
        ("unicode-cyclic.pst", "pst", "High"),
        ("ansi-permute.pst", "pst-ansi", "Compressible"),
        ("unicode-permute.ost", "ost", "Compressible"),
        ("large-pages.ost", "ost-2013", "None"),
    ] {
        holds_what_is_recorded(name);
        let snapshot = direct(name);
        assert_eq!(snapshot.capabilities().format.id, format);
        let shown = detail(&snapshot, None, "Encoding").unwrap();
        assert!(shown.starts_with(encoding), "{shown}");
        assert_eq!(detail(&snapshot, None, "Password"), None);
        let contents = detail(&snapshot, None, "Contents").unwrap();
        assert_eq!(contents.ends_with("(OST)"), name.ends_with(".ost"));
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    }
}

#[test]
fn a_store_with_a_password_opens_and_says_that_it_protects_nothing() {
    let snapshot = direct("items.pst");
    let notice = "This file has an Outlook password. Its contents are not encrypted.";
    assert_eq!(detail(&snapshot, None, "Password").as_deref(), Some(notice));
    assert_eq!(snapshot.warnings, [notice]);
    assert_eq!(
        text(&snapshot, "Sent Items/0001 Sent/Message.txt"),
        "With other files.\r\n"
    );
}

#[test]
fn info_shows_a_message_and_its_node() {
    let snapshot = direct("unicode-permute.pst");
    let id = entry(&snapshot, "Входящие/0002 RE_ Plan 1_2").id;
    let shown = |label| detail(&snapshot, Some(id), label).unwrap();
    assert_eq!(shown("From"), "Sender Example <sender@example.com>");
    assert_eq!(shown("Subject"), "RE: Plan 1/2");
    assert_eq!(shown("Received"), "2024-01-17 21:20:00 UTC");
    assert_eq!(shown("Item class"), "IPM.Note");
    let node = shown("Node");
    let image = entry(&snapshot, "Входящие/0002 RE_ Plan 1_2/image.png");
    assert_eq!(image.modified.as_deref(), Some("2024-01-17 21:20:00"));
    let shown = |label| detail(&snapshot, Some(image.id), label).unwrap();
    assert!(shown("Node").starts_with(&format!("{node}/0x")));
    assert_eq!(shown("Content type"), "image/png");
    assert_eq!(shown("Content-ID"), "image-1@example.com");
}

/// A contact has no text, and a draft has no headers: a list of their
/// properties shows what they hold.
#[test]
fn items_that_are_no_received_mail_have_a_list_of_properties() {
    let snapshot = direct("items.pst");
    let contact = text(&snapshot, "Contacts/0001 Reader Example/Properties.txt");
    for line in [
        "Kind: IPM.Contact\r\n",
        "First name: Reader\r\n",
        "Company: Example, Inc.\r\n",
        "Postal address: 1 Main Street\r\n    Exampleville\r\n",
        "Email address: reader@example.com\r\n",
    ] {
        assert!(contact.contains(line), "{line:?} in {contact}");
    }
    let meeting = text(&snapshot, "Calendar/0001 Review/Properties.txt");
    for line in [
        "Start: 2024-01-17 21:20:00 UTC\r\n",
        "End: 2024-01-17 22:20:00 UTC\r\n",
        "Location: Room 1\r\n",
        "All day: no\r\n",
    ] {
        assert!(meeting.contains(line), "{line:?} in {meeting}");
    }
    let sent = text(&snapshot, "Sent Items/0001 Sent/Properties.txt");
    let start = "From: Sender Example <sender@example.com>\r\n\
         To: Reader Example <reader@example.com>\r\n\
         Cc: Second Reader <second@example.com>\r\n\
         Bcc: Third Reader <third@example.com>\r\n";
    assert!(sent.starts_with(start), "{sent}");
}

#[test]
fn a_link_is_text_and_is_not_opened() {
    let snapshot = direct("items.pst");
    let link = entry(&snapshot, "Sent Items/0001 Sent/linked.doc");
    let error = read(&snapshot, link.id).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(reason)
            if reason.contains(r"\\server\share\linked.doc") && reason.contains("does not open links")),
        "{error:?}"
    );
    let empty = entry(&snapshot, "Sent Items/0001 Sent/nothing.txt");
    assert!(matches!(
        read(&snapshot, empty.id),
        Err(ArchiveError::Unsupported(_))
    ));
    let object = read(
        &snapshot,
        entry(&snapshot, "Sent Items/0001 Sent/drawing").id,
    )
    .unwrap();
    assert_eq!(object[..8], *b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1");
    assert_eq!(object.len(), 512);
    let report = test(&snapshot);
    assert!(matches!(report.outcome, TestOutcome::Unverified));
    assert_eq!(report.unverified, 2);
}

#[test]
fn folder_names_without_an_encoding_can_be_read_in_another_one() {
    let snapshot = direct("ansi-permute.pst");
    let folder = &snapshot.entries[0];
    assert_eq!(folder.name.display, "Входящие");
    assert_eq!(folder.name.encoding, Some(FilenameEncoding::Windows1251));
    assert_eq!(folder.name.provenance, NameProvenance::DetectedEncoding);
    assert_eq!(folder.name.state, NameState::Resolved);
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Windows1252),
            ..FilenameChoice::default()
        },
        ..FilenamePolicy::default()
    };
    let changed = builtin_registry()
        .open(
            &fixture("ansi-permute.pst"),
            &policy,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
    // The name of the message has an encoding in the store and stays.
    let report = "Âõîäÿùèå/0003 Отчёт";
    assert_eq!(
        entry(&changed, report).name.provenance,
        NameProvenance::UserFallback
    );
}

#[test]
fn cancel_stops_inside_an_attachment() {
    let snapshot = direct("unicode-permute.pst");
    let data = entry(&snapshot, "Входящие/0002 RE_ Plan 1_2/data.bin");
    assert_eq!(data.size, 20_000);
    cancel_inside(&snapshot, data.id, 1);
}

#[test]
fn limits_of_an_open_hold() {
    let path = fixture("unicode-permute.pst");
    for limits in [
        ArchiveLimits {
            max_entries: 5,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 100,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_read_bytes: 10_000,
            ..ArchiveLimits::default()
        },
    ] {
        let error = open_with(&path, &limits).unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    }
}
