//! Message bases of The Bat! (#1044), against what TheBat::Read_TBB found, as
//! recorded in tests/fixtures/thebat/manifest.txt.
use super::*;
use crate::archive::members::test_support;
use crate::archive::{EntryVerdict, OpenFailure, TestOutcome, diagnose_open};

/// The size of the header of a record, and of the file's.
const HEADER: usize = 48;
const START: usize = 3080;

fn base() -> Vec<u8> {
    fs::read(fixture("../thebat/messages.tbb")).unwrap()
}

/// The offset, size and flags of each message.
fn recorded() -> Vec<(usize, usize, String)> {
    let manifest = fs::read_to_string(fixture("../thebat/manifest.txt")).unwrap();
    assert!(manifest.contains(&format!("file messages.tbb {}\n", sha256(&base()))));
    let found: Vec<_> = manifest
        .lines()
        .filter_map(|line| line.strip_prefix("message messages.tbb "))
        .map(|line| {
            let mut fields = line.split(' ');
            let mut next = || fields.next().unwrap();
            let offset = next().parse().unwrap();
            (offset, next().parse().unwrap(), next().to_owned())
        })
        .collect();
    assert_eq!(found.len(), 6);
    found
}

fn put(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn opened(dir: &Folder, bytes: &[u8]) -> ArchiveSnapshot {
    open(&dir.write("messages.tbb", bytes), &budget(), None).unwrap()
}

/// The reason of the entry `name`, which a test has to call damaged.
fn damage(doc: &ArchiveSnapshot, name: &str) -> String {
    let id = entry(doc, name);
    let error = read_entry(doc, id).unwrap_err();
    let ArchiveError::InvalidArchive(reason) = error else {
        panic!("{error:?}")
    };
    let report = test_support::test(doc);
    assert_eq!(report.outcome, TestOutcome::Damaged);
    for tested in &report.entries {
        let damaged = matches!(tested.verdict, EntryVerdict::Damaged { .. });
        let unread = detail(doc, tested.entry_id, "Not read").is_some();
        assert_eq!(damaged, unread, "{:?}", tested.verdict);
    }
    let warned = |warning: &String| warning.contains("The base is damaged");
    assert!(doc.warnings.iter().any(warned), "{:?}", doc.warnings);
    reason
}

#[test]
fn a_base_lists_each_message_as_it_was_received_with_its_parts() {
    let doc = open(&fixture("../thebat/messages.tbb"), &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "tbb");
    assert_eq!(
        paths(&doc),
        [
            "0001 Plan.eml",
            "0001 Plan/Message.txt",
            "0002 Deleted.eml",
            "0002 Deleted/Message.txt",
            "0003 Отчёт.eml",
            "0003 Отчёт/Message.txt",
            "0003 Отчёт/data.bin",
            "0004.eml",
            "0005 Meeting 24_12.eml",
            "0005 Meeting 24_12/Message.txt",
            "0006 Plan.eml",
            "0006 Plan/Message.txt",
        ]
    );
    let base = base();
    let raw: Vec<_> = doc
        .entries
        .iter()
        .filter(|entry| !entry.name.display.contains('/'))
        .collect();
    for (message, (offset, size, flags)) in raw.iter().zip(recorded()) {
        let bytes = read_entry(&doc, message.id).unwrap();
        assert_eq!(
            bytes,
            base[offset..offset + size],
            "{}",
            message.name.display
        );
        let shown = detail(&doc, message.id, "Status").unwrap();
        for (flag, word) in [('D', "deleted"), ('o', "read"), ('F', "flagged")] {
            let has = shown.split(", ").any(|shown| shown == word);
            assert_eq!(has, flags.contains(flag), "{shown}: {flags}");
        }
    }
    let read = |name| read_entry(&doc, entry(&doc, name)).unwrap();
    // A From line is no border here, and nothing is escaped.
    assert_eq!(
        read("0001 Plan/Message.txt"),
        b"First line.\r\nFrom here on.\r\n"
    );
    assert_eq!(read("0003 Отчёт/data.bin"), (0..16).collect::<Vec<u8>>());
    assert_eq!(read("0004.eml"), b"");
}

#[test]
fn info_shows_what_the_base_says_of_a_message() {
    let doc = open(&fixture("../thebat/messages.tbb"), &budget(), None).unwrap();
    let shown = |name, label| detail(&doc, entry(&doc, name), label);
    let is = |name, label, value| assert_eq!(shown(name, label).as_deref(), Some(value));
    is("0001 Plan.eml", "Received", "2024-01-17 08:00:00 UTC");
    is("0001 Plan.eml", "Subject", "Plan");
    is("0002 Deleted.eml", "Status", "deleted, read");
    is("0004.eml", "Status", "unread");
    is("0005 Meeting 24_12.eml", "Subject", "Meeting 24/12");
    is("0005 Meeting 24_12.eml", "Status", "read, flagged");
    is("0005 Meeting 24_12.eml", "Priority", "high");
    is("0005 Meeting 24_12.eml", "Color group", "3");
    is("0006 Plan.eml", "Priority", "low");
    assert_eq!(shown("0001 Plan.eml", "Priority"), None);
    assert_eq!(fact(&doc, "Messages").as_deref(), Some("6"));
    let deleted = fact(&doc, "Deleted messages").unwrap();
    assert!(deleted.starts_with("1. "), "{deleted}");
    // The date is that of the message, and else when it was received.
    let time = |name| {
        doc.entry(entry(&doc, name))
            .unwrap()
            .modified_time
            .utc_seconds
    };
    assert_eq!(time("0006 Plan/Message.txt"), Some(1_705_563_000));
    assert_eq!(time("0002 Deleted.eml"), Some(1_705_478_401));
    // Its attachment is not in the message.
    let warnings = |name| &doc.entry(entry(&doc, name)).unwrap().warnings;
    assert!(warnings("0006 Plan.eml")[0].contains("as files in another folder"));
    assert!(warnings("0003 Отчёт.eml").is_empty());
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn messages_around_a_damaged_record_are_read() {
    let dir = Folder::new();
    let messages = recorded();
    let (second, size, _) = messages[1];
    // The word at the start of the second record.
    let mut bytes = base();
    bytes[second - HEADER] ^= 1;
    let doc = opened(&dir, &bytes);
    let gap = format!("Unreadable data at {}", second - HEADER);
    let reason = damage(&doc, &gap);
    assert!(
        reason.contains(&format!("{} bytes", HEADER + size)),
        "{reason}"
    );
    assert_eq!(
        paths(&doc)[..3],
        ["0001 Plan.eml", "0001 Plan/Message.txt", &gap]
    );
    assert_eq!(paths(&doc)[3], "0002 Отчёт.eml");
    assert_eq!(
        read_entry(&doc, entry(&doc, "0002 Отчёт/data.bin"))
            .unwrap()
            .len(),
        16
    );
    // The last record.
    let (last, size, _) = messages[5];
    let mut bytes = base();
    bytes[last - HEADER] ^= 1;
    let doc = opened(&dir, &bytes);
    let reason = damage(&doc, &format!("Unreadable data at {}", last - HEADER));
    assert!(reason.contains(&format!("{} bytes", HEADER + size)));
}

#[test]
fn messages_that_the_header_of_a_base_passes_over_are_found() {
    let dir = Folder::new();
    let whole = opened(&dir, &base());
    let messages = recorded();
    let (second, last) = (messages[1].0 - HEADER, messages[5].0);
    // Too small, inside of a message, at a later one, after the last one, at
    // the end and beyond it.
    let end = base().len();
    let wrong = [
        0,
        7,
        START + 100,
        second,
        last,
        end - 1,
        end,
        end + 1,
        u32::MAX as usize,
    ];
    for start in wrong {
        let mut bytes = base();
        put(&mut bytes, 4, start as u32);
        let doc = opened(&dir, &bytes);
        assert_eq!(paths(&doc), paths(&whole), "{start}");
        assert_eq!(fact(&doc, "Messages").as_deref(), Some("6"));
        let warning = format!("start at byte {start}, and there is one at byte {START}");
        let shown = &doc.warnings;
        assert!(shown.iter().any(|one| one.contains(&warning)), "{shown:?}");
    }
    // A header that is larger than the usual one, without a message in it.
    let mut bytes = base();
    bytes.splice(START..START, [0xff; 100]);
    put(&mut bytes, 4, START as u32 + 100);
    let doc = opened(&dir, &bytes);
    assert_eq!(paths(&doc), paths(&whole));
    let none = |doc: &ArchiveSnapshot| doc.warnings.iter().all(|one| !one.contains("header"));
    assert!(none(&doc) && none(&whole));
}

#[test]
fn a_message_with_a_wrong_length_is_shown_up_to_the_next_one() {
    let dir = Folder::new();
    let (third, size, _) = recorded()[2].clone();
    for wrong in [size as u32 + 1, 0x7fff_ffff, u32::MAX] {
        let mut bytes = base();
        put(&mut bytes, third - HEADER + 36, wrong);
        let doc = opened(&dir, &bytes);
        let reason = damage(&doc, "0003 Отчёт (missing end)");
        let expected = format!("has {wrong} bytes, and only {size} are there");
        assert!(reason.contains(&expected), "{reason}");
        let whole = read_entry(&doc, entry(&doc, "0003 Отчёт.eml")).unwrap();
        assert_eq!(whole, base()[third..third + size]);
        assert_eq!(fact(&doc, "Messages").as_deref(), Some("6"));
    }
    // A length that is too small leaves the rest of the message.
    let mut bytes = base();
    put(&mut bytes, third - HEADER + 36, 200);
    let doc = opened(&dir, &bytes);
    let reason = damage(&doc, &format!("Unreadable data at {}", third + 200));
    assert!(
        reason.contains(&format!("{} bytes", size - 200)),
        "{reason}"
    );
    assert_eq!(fact(&doc, "Messages").as_deref(), Some("6"));
}

#[test]
fn a_base_that_is_cut_short_shows_what_is_there() {
    let dir = Folder::new();
    let whole = base();
    let (last, size, _) = recorded()[5].clone();
    let doc = opened(&dir, &whole[..last + 40]);
    let reason = damage(&doc, "0006 Plan (missing end)");
    assert!(
        reason.contains(&format!("has {size} bytes, and only 40")),
        "{reason}"
    );
    let doc = opened(&dir, &whole[..last - 10]);
    let reason = damage(&doc, &format!("Unreadable data at {}", last - HEADER));
    assert!(reason.contains("38 bytes"), "{reason}");
    // Every cut opens or is refused with a reason.
    for cut in (0..whole.len()).step_by(7) {
        let path = dir.write("messages.tbb", &whole[..cut]);
        if let Err(error) = open(&path, &budget(), None) {
            assert!(cut <= START + HEADER, "{cut}: {error}");
        }
    }
    let empty = opened(&dir, &whole[..START]);
    assert!(empty.entries.is_empty() && empty.warnings.is_empty());
}

#[test]
fn listing_a_base_and_reading_a_message_can_be_canceled() {
    let token = CancellationToken::new();
    token.cancel();
    let path = fixture("../thebat/messages.tbb");
    let canceled = TraversalBudget::new(TraversalLimits::default(), &token);
    let error = open(&path, &canceled, None).unwrap_err();
    assert_eq!(error, ArchiveError::Cancelled);
    let dir = Folder::new();
    let mut bytes = base()[..START].to_vec();
    let mail = [b"Subject: long\r\n\r\n".as_slice(), &[b'x'; 3 << 20]].concat();
    bytes.extend_from_slice(&base()[START..START + HEADER]);
    bytes.extend_from_slice(&mail);
    put(&mut bytes, START + 36, mail.len() as u32);
    let doc = opened(&dir, &bytes);
    test_support::cancel_inside(&doc, entry(&doc, "0001 long.eml"), 1);
}

/// What an encrypted base looks like is not known, so ArcForge says that the
/// file can be one.
#[test]
fn a_file_without_the_layout_of_a_base_is_refused_with_the_reason() {
    let dir = Folder::new();
    let mut no_records = base()[..START].to_vec();
    no_records.extend((0..4000_u32).map(|n| (n * 7 % 251) as u8));
    for bytes in [vec![0x9a; 5000], no_records] {
        let path = dir.write("messages.tbb", &bytes);
        let error = open(&path, &budget(), None).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if text.contains("can encrypt its bases")),
            "{error:?}"
        );
        let shown = diagnose_open(&path, &error);
        assert!(
            matches!(&shown.failure, OpenFailure::Other { reason }
                if reason.starts_with("The Bat! message base")),
            "{shown:?}"
        );
    }
    // The name alone claims nothing that has a signature of its own.
    let path = dir.write("messages.tbb", b"From: a@example.org\nSubject: x\n\nbody\n");
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "eml");
    // And the signature needs no name.
    let path = dir.write("copy.bin", &base());
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "tbb");
}
