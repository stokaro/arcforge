//! Messages as mail files (#1043). `eml.txt` has what Python's `email`
//! package finds in each of them.

use std::cell::Cell;
use std::collections::BTreeMap;

use super::damage::{Patch, lose};
use super::*;
use crate::archive::{
    ChosenFile, ExtractionLimits, ExtractionSelection, ExtractionStatus, MessageExportReport,
    MessageFiles, message_files,
};

const STORES: [&str; 10] = [
    "ansi-permute.pst",
    "export.pst",
    "gaps.pst",
    "items.pst",
    "large-pages.ost",
    "pages.pst",
    "rich.pst",
    "unicode-cyclic.pst",
    "unicode-permute.ost",
    "unicode-permute.pst",
];

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn select(snapshot: &ArchiveSnapshot, names: &[&str]) -> ExtractionSelection {
    ExtractionSelection::Entries(names.iter().map(|name| entry(snapshot, name).id).collect())
}

fn files(snapshot: &ArchiveSnapshot, selection: &ExtractionSelection) -> MessageFiles {
    message_files(snapshot, selection, &CancellationToken::new()).unwrap()
}

fn write(files: &MessageFiles, folder: &Path, cancel: &CancellationToken) -> MessageExportReport {
    files
        .write_into(folder, &ExtractionLimits::default(), cancel, &mut |_| {})
        .unwrap()
}

/// Export into a new folder, and give what each file has.
fn exported(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
) -> (MessageExportReport, BTreeMap<String, Vec<u8>>) {
    let folder = Folder::new();
    let to = folder.write("in", b"").with_file_name("out");
    std::fs::create_dir(&to).unwrap();
    let report = write(&files(snapshot, selection), &to, &CancellationToken::new());
    let found = report
        .files
        .iter()
        .map(|file| {
            (
                file.path.clone(),
                std::fs::read(to.join(&file.path)).unwrap(),
            )
        })
        .collect();
    (report, found)
}

fn inside(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// What the store has of a message, but for what ArcForge made of it.
fn stored(snapshot: &ArchiveSnapshot, message: &str) -> Vec<Vec<u8>> {
    let below = format!("{message}/");
    let shown = names(snapshot);
    let rtf_only = !shown.iter().any(|name| {
        [".txt", ".html"]
            .map(|kind| format!("{below}Message{kind}"))
            .contains(name)
    });
    snapshot
        .entries
        .iter()
        .zip(&shown)
        .filter(|(entry, name)| {
            let last = name.rsplit('/').next().unwrap();
            name.starts_with(&below)
                && !entry.is_directory
                && !matches!(
                    last,
                    "Headers.txt" | "Properties.txt" | "linked.doc" | "nothing.txt"
                )
                && (last != "Message.rtf" || rtf_only)
                // It is next to an encrypted content, and the report says so.
                && !name.contains("0007 Encrypted/Message.")
        })
        .map(|(entry, _)| read(snapshot, entry.id).unwrap())
        .collect()
}

/// Python found the parts in these files, so they are right when they have
/// the hash that it read, and when the parts are those of the store.
#[test]
fn another_reader_finds_every_part_with_the_bytes_of_the_store() {
    let record = std::fs::read_to_string(fixture("eml.txt")).unwrap();
    for name in STORES {
        let snapshot = direct(name);
        let (report, found) = exported(&snapshot, &ExtractionSelection::All);
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert!(!report.incomplete(), "{report:?}");
        assert_eq!(report.planned, found.len() as u64);
        let start = format!("file {name} ");
        let recorded = record.lines().filter(|line| line.starts_with(&start));
        assert_eq!(recorded.count(), found.len(), "{name}");
        for (path, bytes) in &found {
            let line = format!("file {name} {} {path}\n", sha(bytes));
            let Some((_, parts)) = record.split_once(&line) else {
                panic!("{path} of {name} is not the file that eml.txt describes");
            };
            let parts = parts.split("\nfile ").next().unwrap();
            let mut hashes: Vec<&str> = parts
                .lines()
                .filter(|line| line.contains(" base64 ") || line.contains("8bit charset"))
                .map(|line| line.rsplit(' ').next().unwrap())
                .collect();
            for part in stored(&snapshot, path.strip_suffix(".eml").unwrap()) {
                if part.windows(16).any(|text| text == b"multipart/signed") {
                    // Python found the text and the signature in it.
                    assert!(bytes.windows(part.len()).any(|text| text == part), "{path}");
                    continue;
                }
                let sum = sha(&part);
                let at = hashes.iter().position(|hash| *hash == sum);
                assert!(
                    at.is_some(),
                    "{path} of {name}: a part of {} bytes",
                    part.len()
                );
                hashes.remove(at.unwrap());
            }
            let made = hashes.len();
            let signed = path.contains("Signed") || path.contains("version");
            let attached = path.contains("Attached");
            let expected = match name {
                _ if signed || attached => 2,
                "items.pst" if path.contains("Sent") => 1,
                "gaps.pst" if path.contains("Header only") => 1,
                _ => 0,
            };
            assert_eq!(made, expected, "{path} of {name}");
        }
    }
}

#[test]
fn an_attached_message_is_not_base64_and_every_line_is_short() {
    let (_, found) = exported(&direct("export.pst"), &ExtractionSelection::All);
    for (path, bytes) in &found {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.replace("\r\n", "").contains(['\r', '\n']), "{path}");
        assert!(text.split("\r\n").all(|line| line.len() <= 998), "{path}");
        let note = "X-ArcForge-Note: Rebuilt from an Outlook file.\r\n This is not the message as it was received.\r\n";
        let header = text.split("\r\n\r\n").next().unwrap();
        assert!(format!("{header}\r\n").contains(note), "{path}");
        assert!(!text.contains("As it was received"), "{path}");
    }
    let attached = String::from_utf8_lossy(&found["Inbox/0006 Attached.eml"]);
    let kinds: Vec<&str> = attached
        .split("Content-Type: message/rfc822\r\nContent-Transfer-Encoding: ")
        .skip(1)
        .map(|rest| rest.split("\r\n").next().unwrap())
        .collect();
    // The message in the first one has only ASCII.
    assert_eq!(kinds, ["8bit", "7bit", "8bit"]);
    let start = attached.split("\r\n\r\n").next().unwrap();
    assert!(
        start.ends_with("Content-Transfer-Encoding: 8bit"),
        "{start}"
    );
}

#[test]
fn the_report_says_what_a_file_does_not_have() {
    let (report, _) = exported(&direct("items.pst"), &ExtractionSelection::All);
    let notes = |path: &str| {
        let file = report.files.iter().find(|file| file.path == path);
        file.unwrap().notes().join("\n")
    };
    let contact = notes("Contacts/0001 Reader Example.eml");
    let kind = "This is a contact and not a message. Its own fields, such as times, are not in";
    assert!(contact.contains(kind), "{contact}");
    assert!(notes("Calendar/0001 Review.eml").contains("This is an appointment and not"));
    let sent = notes("Sent Items/0001 Sent.eml");
    assert!(sent.contains("The store has no headers for it."), "{sent}");
    assert!(sent.contains(r"\\server\share\linked.doc"), "{sent}");
    assert!(sent.contains("nothing.txt: "), "{sent}");

    let (report, _) = exported(&direct("export.pst"), &ExtractionSelection::All);
    let lacking: Vec<(&str, usize)> = report
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.notes().len()))
        .filter(|(_, notes)| *notes > 0)
        .collect();
    assert_eq!(lacking.len(), 5, "{lacking:?}");
    let rich = exported(&direct("rich.pst"), &ExtractionSelection::All).0;
    let both = rich
        .files
        .iter()
        .find(|file| file.path.ends_with("Both.eml"));
    assert_eq!(both.unwrap().notes(), [""; 0]);
}

#[test]
fn a_damaged_part_is_left_out_and_named() {
    let snapshot = direct("export.pst");
    let (_, whole) = exported(&snapshot, &ExtractionSelection::All);
    // The bytes of a small attachment are next to its name and are lost with
    // it. A larger one has blocks of its own.
    for (picture, named) in [
        ("image1.png", "Attachment 0x"),
        ("image2.png", "image2.png: "),
    ] {
        let mut patch = Patch::of("export.pst");
        let picture = entry(&snapshot, &format!("Inbox/0003 Page/{picture}")).id;
        let start = &read(&snapshot, picture).unwrap()[..200];
        let at = patch.bytes.windows(200).position(|window| window == start);
        patch.bytes[at.unwrap()] ^= 1;
        let (_folder, snapshot) = patch.open();
        let (report, found) = exported(&snapshot, &ExtractionSelection::All);
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert!(report.incomplete());
        let damaged: Vec<_> = report
            .files
            .iter()
            .filter(|file| !file.damaged.is_empty())
            .collect();
        assert_eq!(damaged.len(), 1);
        assert_eq!(damaged[0].path, "Inbox/0003 Page.eml");
        let reason = &damaged[0].damaged[..];
        assert!(
            matches!(reason, [one] if one.starts_with(named) && one.contains("checksum")),
            "{reason:?}"
        );
        for (path, bytes) in &found {
            assert_eq!(*bytes == whole[path], !path.ends_with("Page.eml"), "{path}");
        }
        let page = String::from_utf8_lossy(&found["Inbox/0003 Page.eml"]);
        let pictures = page.matches("Content-Type: image/png").count();
        assert_eq!(pictures, 2, "{page}");
        assert!(page.contains("filename=\"Not in this file.txt\""), "{page}");
    }
}

/// The store has no headers for the message, so its fields are made of these.
#[test]
fn a_damaged_field_of_a_message_is_named_and_makes_the_export_incomplete() {
    for (tag, kind, label, field) in [
        (tag::SUBJECT, 0x1f, "Subject", "Subject:"),
        (tag::SENDER_NAME, 0x1f, "Sender", "\"Sender Example\""),
        (tag::SENDER_ADDRESS, 0x1f, "Sender", "<sender@example.com>"),
        (tag::SENT, 0x40, "Time sent", ""),
    ] {
        let mut patch = Patch::of("gaps.pst");
        let node = patch.message_at("Inbox", 7);
        lose(&mut patch, node, tag, kind);
        let (_folder, snapshot) = patch.open();
        let (report, found) = exported(&snapshot, &ExtractionSelection::All);
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert!(report.incomplete());
        let damaged: Vec<_> = report
            .files
            .iter()
            .filter(|file| !file.damaged.is_empty())
            .collect();
        assert_eq!(damaged.len(), 1, "{label}");
        let reasons = &damaged[0].damaged[..];
        assert!(
            matches!(reasons, [one] if one.starts_with(&format!("{label}: ")) && one.contains("no item")),
            "{reasons:?}"
        );
        let text = String::from_utf8_lossy(&found[&damaged[0].path]);
        let (header, _) = text.split_once("\r\n\r\n").unwrap();
        assert!(field.is_empty() || !header.contains(field), "{header}");
        assert!(header.contains("reader@example.com"), "{header}");
    }
}

#[test]
fn a_message_that_cannot_be_read_has_no_file_and_is_named() {
    let mut patch = Patch::new();
    let node = patch.message("Sent Items");
    let at = patch.block(node.data).start;
    patch.bytes[at + 40] ^= 1;
    let (_folder, snapshot) = patch.open();
    let (report, found) = exported(&snapshot, &ExtractionSelection::All);
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert!(report.incomplete());
    assert_eq!((report.planned, found.len()), (3, 2));
    let [unread] = &report.unread[..] else {
        panic!("{report:?}")
    };
    assert!(unread.path.starts_with("Sent Items/0001"), "{unread:?}");
    assert!(unread.reason.contains("wrong checksum"), "{unread:?}");
}

/// No name of a store leads out of its folder. If one did, its message would be
/// named as the others that have no file.
#[test]
fn a_message_whose_path_leads_out_of_the_folder_is_named() {
    let snapshot = direct("export.pst");
    let folder = Folder::new();
    let to = folder.write("in", b"").with_file_name("out");
    std::fs::create_dir(&to).unwrap();
    let mut files = files(&snapshot, &select(&snapshot, &["Inbox/Secured"]));
    files.set_path(0, "../escape.eml");
    let report = write(&files, &to, &CancellationToken::new());
    assert!(report.incomplete());
    assert_eq!((report.planned, report.files.len()), (4, 3));
    let [unread] = &report.unread[..] else {
        panic!("{report:?}")
    };
    assert_eq!(unread.path, "../escape.eml");
    assert!(
        unread.reason.contains("leads out of the folder"),
        "{unread:?}"
    );
    assert!(!to.with_file_name("escape.eml").exists());
}

#[test]
fn a_folder_stands_for_its_messages_and_keeps_its_folders() {
    let snapshot = direct("export.pst");
    let paths = |names: &[&str]| -> Vec<String> {
        let files = files(&snapshot, &select(&snapshot, names));
        files.paths().map(str::to_owned).collect()
    };
    let all = paths(&["Inbox"]);
    assert_eq!(all.len(), 10);
    assert_eq!(all[0], "Inbox/0001 Bcc.eml");
    assert!(all.contains(&"Inbox/Secured/0001 Signed.eml".to_owned()));
    let secured = paths(&["Inbox/Secured"]);
    assert_eq!(secured.len(), 4);
    assert_eq!(secured[0], "Secured/0001 Signed.eml");
    assert_eq!(paths(&["Inbox/0001 Bcc"]), ["0001 Bcc.eml"]);
    // An attached message, alone and with the one that has it.
    let old = "Inbox/0006 Attached/Headers/Old";
    assert_eq!(paths(&[old]), ["Old.eml"]);
    assert_eq!(paths(&["Inbox/0006 Attached", old]), ["0006 Attached.eml"]);
    let one = files(&snapshot, &select(&snapshot, &["Inbox/0001 Bcc"]));
    assert_eq!(one.name.as_deref(), Some("Bcc.eml"));
    assert!(snapshot.exports_messages());
    assert!(snapshot.has_messages(entry(&snapshot, "Inbox/Secured").id));
    assert!(!snapshot.has_messages(entry(&snapshot, "Inbox/0001 Bcc/Message.txt").id));

    let part = select(&snapshot, &["Inbox/0001 Bcc/Message.txt"]);
    let error = message_files(&snapshot, &part, &CancellationToken::new()).unwrap_err();
    assert!(
        error.to_string().contains("Only parts of a message"),
        "{error}"
    );
}

#[test]
fn names_that_are_taken_get_another_one() {
    let snapshot = direct("export.pst");
    let selection = select(&snapshot, &["Inbox/0001 Bcc"]);
    let folder = Folder::new();
    let old = folder.write("0001 Bcc.eml", b"Someone's file");
    let to = old.parent().unwrap();
    let report = write(&files(&snapshot, &selection), to, &CancellationToken::new());
    assert_eq!(std::fs::read(&old).unwrap(), b"Someone's file");
    assert_eq!(report.files.len(), 1);
    assert_ne!(report.files[0].path, "0001 Bcc.eml");
    assert!(to.join(&report.files[0].path).is_file(), "{report:?}");
}

#[test]
fn one_file_is_replaced_only_when_the_panel_asked_about_it() {
    let snapshot = direct("export.pst");
    let files = files(&snapshot, &select(&snapshot, &["Inbox/0001 Bcc"]));
    let folder = Folder::new();
    let path = folder.write("Bcc.eml", b"old");
    let to = path.parent().unwrap().to_owned();
    let write = |chosen: ChosenFile, cancel: &CancellationToken| {
        files.write_one(chosen, &StreamLimits::default(), cancel, &mut |_| {})
    };
    let go = CancellationToken::new();
    let error = write(ChosenFile::new(path.clone()), &go).unwrap_err();
    assert!(
        matches!(error, ArchiveError::DestinationExists(_)),
        "{error:?}"
    );
    // Another file took the name after the question.
    let chosen = ChosenFile::after_panel(path.clone()).unwrap();
    std::fs::rename(folder.write("other", b"other"), &path).unwrap();
    let error = write(chosen, &go).unwrap_err();
    assert_eq!(error, ArchiveError::DestinationChanged);
    assert_eq!(std::fs::read(&path).unwrap(), b"other");
    // A file appeared that the panel did not ask about.
    let new = to.join("New.eml");
    let chosen = ChosenFile::after_panel(new.clone()).unwrap();
    std::fs::write(&new, b"new").unwrap();
    write(chosen, &go).unwrap_err();
    assert_eq!(std::fs::read(&new).unwrap(), b"new");
    // Canceled before it is there.
    let stopped = CancellationToken::new();
    stopped.cancel();
    let chosen = ChosenFile::after_panel(path.clone()).unwrap();
    assert_eq!(
        write(chosen, &stopped).unwrap_err(),
        ArchiveError::Cancelled
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"other");
    assert_eq!(inside(&to), ["Bcc.eml", "New.eml"]);

    let report = write(ChosenFile::after_panel(path.clone()).unwrap(), &go).unwrap();
    let written = std::fs::read(&path).unwrap();
    assert!(written.starts_with(b"Received: "));
    assert_eq!(report.bytes_written, written.len() as u64);
    assert_eq!(report.files[0].path, path.to_string_lossy());
    assert_eq!(inside(&to), ["Bcc.eml", "New.eml"]);
    assert!(ChosenFile::after_panel(to).is_err());
}

/// Cancel inside a file that is being written.
#[test]
fn cancel_leaves_no_unfinished_file() {
    let snapshot = direct("unicode-permute.pst");
    let chosen = files(
        &snapshot,
        &select(&snapshot, &["Входящие/0002 RE_ Plan 1_2"]),
    );
    let folder = Folder::new();
    let to = folder.write("in", b"").parent().unwrap().to_owned();
    let cancel = CancellationToken::new();
    let seen = Cell::new(0);
    let error = chosen
        .write_one(
            ChosenFile::new(to.join("Plan.eml")),
            &StreamLimits::default(),
            &cancel,
            &mut |now| {
                seen.set(now.total_bytes_written);
                if now.total_bytes_written > 0 {
                    cancel.cancel();
                }
            },
        )
        .unwrap_err();
    assert_eq!(error, ArchiveError::Cancelled);
    assert!(seen.get() > 0);
    assert_eq!(inside(&to), ["in"]);

    // Several messages go into a folder. The files that were finished stay,
    // and the one that was being written does not.
    let whole = exported(&snapshot, &ExtractionSelection::All).1;
    let size = whole.values().map(Vec::len).max().unwrap() as u64;
    let before: u64 = whole["Входящие/0001 Plan.eml"].len() as u64;
    let out = to.join("out");
    std::fs::create_dir(&out).unwrap();
    let cancel = CancellationToken::new();
    let report = files(&snapshot, &ExtractionSelection::All)
        .write_into(&out, &ExtractionLimits::default(), &cancel, &mut |now| {
            if now.completed_entries == 1 && now.bytes_written > before {
                assert!(now.bytes_written < before + size);
                // What a killed export would leave: no name of a message.
                let there = inside(&out.join("Входящие"));
                assert_eq!(there.len(), 2, "{there:?}");
                assert!(there[0].starts_with(".arcforge-extract-"), "{there:?}");
                assert_eq!(there[1], "0001 Plan.eml");
                cancel.cancel();
            }
        })
        .unwrap();
    assert_eq!(report.status, ExtractionStatus::Cancelled);
    assert_eq!(report.warnings, [""; 0]);
    assert_eq!((report.planned, report.files.len()), (5, 1));
    assert_eq!(report.files[0].path, "Входящие/0001 Plan.eml");
    assert_eq!(report.bytes_written, before);
    assert_eq!(inside(&out), ["Входящие"]);
    assert_eq!(inside(&out.join("Входящие")), ["0001 Plan.eml"]);
}

/// Another program takes the name while the message is written.
#[test]
fn a_name_that_is_taken_during_the_export_is_not_replaced() {
    let snapshot = direct("export.pst");
    let folder = Folder::new();
    let to = folder.write("in", b"").parent().unwrap().to_owned();
    let files = files(&snapshot, &select(&snapshot, &["Inbox/0001 Bcc"]));
    let name = files.paths().next().unwrap().to_owned();
    let taken = to.join(&name);
    let report = files
        .write_into(
            &to,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |now| {
                if now.bytes_written > 0 && !taken.exists() {
                    std::fs::write(&taken, b"theirs").unwrap();
                }
            },
        )
        .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert_eq!(std::fs::read(&taken).unwrap(), b"theirs");
    let [file] = &report.files[..] else {
        panic!("{report:?}");
    };
    assert_ne!(file.path, name);
    let written = std::fs::read(to.join(&file.path)).unwrap();
    assert_eq!(file.bytes_written, written.len() as u64);
    assert_eq!(inside(&to).len(), 3, "{:?}", inside(&to));
}

#[test]
fn a_store_without_messages_and_another_format_have_no_export() {
    let snapshot = direct("unicode-permute.pst");
    let empty = select(&snapshot, &["Q1_Q2"]);
    let error = message_files(&snapshot, &empty, &CancellationToken::new()).unwrap_err();
    assert!(
        error.to_string().contains("no message in the selection"),
        "{error}"
    );
    let base = fixture("../thebat/messages.tbb");
    let snapshot = open_with(&base, &ArchiveLimits::default()).unwrap();
    assert!(!snapshot.exports_messages());
    let all = ExtractionSelection::All;
    let error = message_files(&snapshot, &all, &CancellationToken::new()).unwrap_err();
    assert!(error.to_string().contains("extract them"), "{error}");
}
