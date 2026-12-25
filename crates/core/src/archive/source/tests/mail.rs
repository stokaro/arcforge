//! Saved mail (#109): messages that Python's email package wrote, a
//! mailbox its mailbox module wrote and a TNEF stream that Debian's tnef
//! read, each part against what those readers decoded, as recorded in
//! tests/fixtures/mail/manifest.txt.
mod rtf;
mod tbb;

use super::*;
use crate::archive::members::test_support::misses_the_rest;
use sha2::{Digest, Sha256};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/mail")
        .join(name)
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn unhex(text: &str) -> String {
    let bytes: Vec<u8> = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect();
    String::from_utf8(bytes).unwrap()
}

fn detail(doc: &ArchiveSnapshot, id: EntryId, key: &str) -> Option<String> {
    doc.session
        .metadata_properties(Some(id))
        .format_details
        .into_iter()
        .find(|f| f.label == key)
        .map(|f| f.value)
}

fn fact(doc: &ArchiveSnapshot, key: &str) -> Option<String> {
    doc.session
        .metadata_properties(None)
        .format_details
        .into_iter()
        .find(|f| f.label == key)
        .map(|f| f.value)
}

fn paths(doc: &ArchiveSnapshot) -> Vec<&str> {
    doc.entries
        .iter()
        .map(|e| e.name.display.as_str())
        .collect()
}

/// The entry of MIME part `number` under `folder`.
fn part(doc: &ArchiveSnapshot, folder: &str, number: &str) -> EntryId {
    let found: Vec<EntryId> = doc
        .entries
        .iter()
        .filter(|e| {
            let parent = e.name.display.rsplit_once('/').map_or("", |(p, _)| p);
            parent.starts_with(folder)
                && detail(doc, e.id, "MIME part").as_deref() == Some(number)
                && detail(doc, e.id, "Message").is_none()
        })
        .map(|e| e.id)
        .collect();
    assert_eq!(
        found.len(),
        1,
        "MIME part {number} in {folder:?}: {:?}",
        paths(doc)
    );
    found[0]
}

#[test]
fn mail_parts_decode_as_python_and_tnef_read_them() {
    let manifest = std::fs::read_to_string(fixture("manifest.txt")).unwrap();
    let mut docs: Vec<(String, ArchiveSnapshot, usize)> = Vec::new();
    for line in manifest.lines().filter(|l| !l.starts_with('#')) {
        let fields: Vec<&str> = line.split(' ').collect();
        let [name, key, size, hash, stored] = fields[..] else {
            panic!("manifest line {line}");
        };
        if docs.last().is_none_or(|(last, ..)| last != name) {
            let doc = open(&fixture(name), &budget(), None).unwrap();
            docs.push((name.to_owned(), doc, 0));
        }
        let (_, doc, checked) = docs.last_mut().unwrap();
        *checked += 1;
        let (folder, number) = match key.split_once(':') {
            Some((message, rest)) if name.ends_with(".mbox") => {
                let raw = doc
                    .entries
                    .iter()
                    .find(|e| detail(doc, e.id, "Message").as_deref() == Some(message))
                    .unwrap_or_else(|| panic!("no message {message}"));
                let folder = raw.name.display.trim_end_matches(".eml").to_owned();
                if rest == "raw" {
                    let data = read_entry(doc, raw.id).unwrap();
                    assert_eq!(data.len().to_string(), size, "{line}");
                    assert_eq!(sha256(&data), hash, "{line}");
                    continue;
                }
                (folder, rest.to_owned())
            }
            _ => (String::new(), key.to_owned()),
        };
        if let Some(number) = number.strip_suffix(":message") {
            // An attached message, as stored, beside a folder of its parts.
            let id = part(doc, &folder, number);
            let data = read_entry(doc, id).unwrap();
            let subject = format!("Subject: {}", unhex(stored));
            assert!(
                data.windows(subject.len()).any(|w| w == subject.as_bytes()),
                "{line}"
            );
            assert!(
                doc.entry(id).unwrap().name.display.ends_with(".eml"),
                "{line}"
            );
            continue;
        }
        let id = if key == "tnef" {
            let wanted = unhex(stored).to_lowercase();
            doc.entries
                .iter()
                .find(|e| e.name.display.to_lowercase() == wanted)
                .unwrap_or_else(|| panic!("no {wanted} in {:?}", paths(doc)))
                .id
        } else {
            part(doc, &folder, &number)
        };
        let data = read_entry(doc, id).unwrap();
        assert_eq!(data.len().to_string(), size, "{line}");
        assert_eq!(sha256(&data), hash, "{line}");
        assert_eq!(doc.entry(id).unwrap().size.to_string(), size, "{line}");
        if stored != "-" && key != "tnef" {
            assert_eq!(
                detail(doc, id, "Stored name"),
                Some(unhex(stored)),
                "{line}"
            );
        }
    }
    // No part that the other readers do not have.
    for (name, doc, checked) in &docs {
        let listed = doc.entries.len();
        assert_eq!(listed, *checked, "{name}: {:?}", paths(doc));
    }
    let formats: Vec<&str> = docs
        .iter()
        .map(|(_, doc, _)| doc.capabilities().format.id.as_str())
        .collect();
    assert_eq!(formats, ["eml", "eml", "mht", "eml", "mbox", "tnef"]);
}

#[test]
fn mail_names_are_decoded_unique_and_safe() {
    let doc = open(&fixture("unicode.eml"), &budget(), None).unwrap();
    assert_eq!(
        paths(&doc),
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
    assert_eq!(fact(&doc, "Subject").as_deref(), Some("Отчёт и вложения"));
    assert_eq!(
        fact(&doc, "To").as_deref(),
        Some("Борис <boris@example.org>")
    );
    let pdf = entry(&doc, "Отчёт.pdf");
    assert_eq!(
        detail(&doc, pdf, "Transfer encoding").as_deref(),
        Some("base64")
    );
    assert_eq!(
        doc.entry(pdf).unwrap().container.codec.as_deref(),
        Some("base64")
    );
    // The message date, in UTC.
    assert_eq!(
        doc.entry(pdf).unwrap().modified.as_deref(),
        Some("2024-12-03 09:15:30")
    );

    let doc = open(&fixture("nested.eml"), &budget(), None).unwrap();
    assert_eq!(
        paths(&doc),
        [
            "Message.txt",
            "Forwarded_ plans.eml",
            "Forwarded_ plans/Message.txt",
            "Forwarded_ plans/plans.zip",
            "Forwarded_ plans/notes.txt",
            "Digest one.eml",
            "Digest one/Message.txt",
            "Digest two.eml",
            "Digest two/Message.txt",
            "notes.txt",
        ]
    );
    let forwarded = entry(&doc, "Forwarded_ plans.eml");
    assert_eq!(
        detail(&doc, forwarded, "Subject").as_deref(),
        Some("Forwarded: plans")
    );
    assert_eq!(
        detail(
            &doc,
            entry(&doc, "Forwarded_ plans/Message.txt"),
            "Transfer encoding"
        )
        .as_deref(),
        Some("quoted-printable")
    );

    let doc = open(&fixture("page.mht"), &budget(), None).unwrap();
    assert_eq!(
        paths(&doc),
        ["page.html", "logo one.png", "style.css", "Page (2).html"]
    );
    let logo = entry(&doc, "logo one.png");
    assert_eq!(
        detail(&doc, logo, "Content-ID").as_deref(),
        Some("<logo@example.com>")
    );
    assert_eq!(
        detail(&doc, logo, "Content-Location").as_deref(),
        Some("https://example.com/docs/images/logo%20one.png")
    );
    assert_eq!(
        fact(&doc, "Snapshot location").as_deref(),
        Some("https://example.com/docs/page.html")
    );

    let doc = open(&fixture("mailbox.mbox"), &budget(), None).unwrap();
    assert_eq!(
        paths(&doc),
        [
            "0001 First.eml",
            "0001 First/Message.txt",
            "0002 Second — with a file.eml",
            "0002 Second — with a file/Message.txt",
            "0002 Second — with a file/report.pdf",
            "0003.eml",
            "0003/Message.txt",
        ]
    );
    assert_eq!(fact(&doc, "Messages").as_deref(), Some("3"));
    // A line the mailbox escaped stays escaped.
    let first = read_entry(&doc, entry(&doc, "0001 First/Message.txt")).unwrap();
    assert!(first.windows(6).any(|w| w == b">From "));

    let doc = open(&fixture("winmail.dat"), &budget(), None).unwrap();
    assert_eq!(
        paths(&doc),
        ["Message.txt", "Quarterly report – final.txt", "logo.png"]
    );
    let report = entry(&doc, "Quarterly report – final.txt");
    assert_eq!(
        detail(&doc, report, "Short name").as_deref(),
        Some("QUARTE~1.TXT")
    );
    assert_eq!(
        doc.entry(report).unwrap().modified.as_deref(),
        Some("2024-12-09 14:30:05")
    );
    let logo = entry(&doc, "logo.png");
    assert_eq!(
        detail(&doc, logo, "Content-ID").as_deref(),
        Some("logo@example.com")
    );
    assert_eq!(
        detail(&doc, logo, "Content type").as_deref(),
        Some("image/png")
    );
    assert_eq!(fact(&doc, "Subject").as_deref(), Some("Quarterly résumé"));
    assert_eq!(fact(&doc, "OEM code page").as_deref(), Some("1252"));
}

#[test]
fn damaged_mail_lists_what_is_there_and_says_what_is_wrong() {
    let doc = open(&fixture("broken.eml"), &budget(), None).unwrap();
    assert_eq!(
        paths(&doc),
        [
            "Message.txt",
            "garbage.bin",
            "encoded.uue",
            "Message (2).txt"
        ]
    );
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.contains("no closing boundary")),
        "{:?}",
        doc.warnings
    );
    misses_the_rest(&doc, 0);
    let encoded = doc.entry(entry(&doc, "encoded.uue")).unwrap();
    assert_eq!(encoded.container.codec.as_deref(), Some("x-uuencode"));
    assert_eq!(read_entry(&doc, encoded.id).unwrap(), b"abc");

    // An encoding nobody decodes, and uuencode without its begin line,
    // stay as stored and say so.
    let dir = Folder::new();
    let path = dir.write(
        "kept.eml",
        b"From: a@example.org\nMIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=b\n\n\
--b\nContent-Transfer-Encoding: x-binhex\n\n(This file must be converted)\n\
--b\nContent-Transfer-Encoding: x-uuencode\n\n#86)C\n\
--b--\n",
    );
    let doc = open(&path, &budget(), None).unwrap();
    let kept: Vec<_> = doc.entries.iter().collect();
    assert_eq!(kept.len(), 2);
    assert!(
        kept[0].warnings[0].contains("“x-binhex” is not decoded"),
        "{:?}",
        kept[0].warnings
    );
    assert!(
        kept[1].warnings[0].contains("no “begin” line"),
        "{:?}",
        kept[1].warnings
    );
    assert_eq!(read_entry(&doc, kept[1].id).unwrap(), b"#86)C");

    // Cut inside the second attachment: the first is whole and readable.
    let doc = open(&fixture("truncated.dat"), &budget(), None).unwrap();
    assert_eq!(paths(&doc), ["Message.txt", "Quarterly report – final.txt"]);
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.contains("ends inside attribute")),
        "{:?}",
        doc.warnings
    );
    misses_the_rest(&doc, entry(&doc, "Message.txt"));
    let whole = open(&fixture("winmail.dat"), &budget(), None).unwrap();
    let name = "Quarterly report – final.txt";
    assert_eq!(
        read_entry(&doc, entry(&doc, name)).unwrap(),
        read_entry(&whole, entry(&whole, name)).unwrap()
    );

    // A stream cut inside its first attribute is not a TNEF stream.
    let bytes = std::fs::read(fixture("winmail.dat")).unwrap();
    let path = dir.write("cut.dat", &bytes[..12]);
    assert!(matches!(
        open(&path, &budget(), None),
        Err(ArchiveError::InvalidArchive(_))
    ));
    // A wrong attribute checksum is told on the attribute's entry.
    let mut bytes = bytes;
    let data = bytes
        .windows(16)
        .position(|w| w == b"Quarterly report")
        .unwrap();
    bytes[data] ^= 1;
    let path = dir.write("checksum.dat", &bytes);
    let doc = open(&path, &budget(), None).unwrap();
    let report = doc.entry(entry(&doc, name)).unwrap();
    assert!(
        report.warnings.iter().any(|w| w.contains("checksum")),
        "{:?}",
        report.warnings
    );
}

#[test]
fn a_mailbox_splits_only_at_a_from_line_that_starts_a_message() {
    let dir = Folder::new();
    let path = dir.write(
        "box.mbox",
        b"From a@example.org Mon Dec  9 10:00:00 2024\n\
Subject: one\n\
\n\
body\n\
From here we go\n\
\n\
From b@example.org Tue Dec 10 10:00:00 2024\n\
Subject: two\n\
\n\
second\n\
From c@example.org Wed Dec 11 10:00:00 2024\n\
Subject: three\n\
\n\
third\n\n",
    );
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "mbox");
    assert_eq!(
        paths(&doc),
        [
            "0001 one.eml",
            "0001 one/Message.txt",
            "0002 two.eml",
            "0002 two/Message.txt",
            "0003 three.eml",
            "0003 three/Message.txt",
        ]
    );
    let read = |name| read_entry(&doc, entry(&doc, name)).unwrap();
    assert_eq!(read("0001 one/Message.txt"), b"body\nFrom here we go\n");
    // A From line with a sender and a date starts a message even without
    // a blank line before it.
    assert_eq!(read("0002 two/Message.txt"), b"second");
    // The blank line at the end separates, as before every From line.
    assert_eq!(read("0003 three.eml"), b"Subject: three\n\nthird\n");
}

/// A subject is no path, so a slash in it does not cut it.
#[test]
fn a_message_is_named_by_its_whole_subject() {
    let dir = Folder::new();
    let long = format!("{}/end", "é".repeat(60));
    let cases = [
        ("Meeting 24/12", "0001 Meeting 24_12"),
        ("Invoice A\\B: \"final\"?", "0002 Invoice A_B_ _final__"),
        ("../x", "0003 .._x"),
        ("/etc/passwd", "0004 _etc_passwd"),
        ("", "0005"),
        ("..", "0006"),
        // "tab", a tab, "here", 0x01 and " end".
        ("=?utf-8?B?dGFiCWhlcmUBIGVuZA==?=", "0007 tab_here_ end"),
        (&long, &format!("0008 {}", "é".repeat(40))),
    ];
    let mut mailbox = String::new();
    for (subject, _) in cases {
        mailbox +=
            &format!("From a@example.org Mon Dec  9 10:00:00 2024\nSubject: {subject}\n\nbody\n\n");
    }
    let path = dir.write("box.mbox", mailbox.as_bytes());
    let doc = open(&path, &budget(), None).unwrap();
    let expected: Vec<String> = cases
        .iter()
        .flat_map(|(_, name)| [format!("{name}.eml"), format!("{name}/Message.txt")])
        .collect();
    assert_eq!(paths(&doc), expected);
    for (at, subject) in [(0, "Meeting 24/12"), (2, "../x"), (7, long.as_str())] {
        let message = entry(&doc, &expected[2 * at]);
        assert_eq!(detail(&doc, message, "Subject").as_deref(), Some(subject));
    }

    // An attached message without a name of its own has the same rule.
    let path = dir.write(
        "outer.eml",
        b"From: a@example.org\nMIME-Version: 1.0\nContent-Type: message/rfc822\n\n\
From: b@example.org\nSubject: ../Meeting 24/12\n\nbody\n",
    );
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(
        paths(&doc),
        [".._Meeting 24_12.eml", ".._Meeting 24_12/Message.txt"]
    );
}

#[test]
fn deep_and_flooded_messages_stay_in_bounds() {
    let dir = Folder::new();
    // Forty multiparts, each inside the one before.
    let mut message = b"From: a@example.org\nMIME-Version: 1.0\n".to_vec();
    for depth in 0..40 {
        message.extend_from_slice(
            format!("Content-Type: multipart/mixed; boundary=\"b{depth}\"\n\n--b{depth}\n")
                .as_bytes(),
        );
    }
    message.extend_from_slice(b"Content-Type: text/plain\n\ninnermost\n");
    for depth in (0..40).rev() {
        message.extend_from_slice(format!("--b{depth}--\n").as_bytes());
    }
    let path = dir.write("deep.eml", &message);
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.entries.len(), 1);
    let deepest = &doc.entries[0];
    assert!(
        deepest
            .warnings
            .iter()
            .any(|w| w.contains("deeper than 32")),
        "{:?}",
        deepest.warnings
    );

    // A header of 200 000 fields is refused by the metadata limit.
    let mut flood = b"From: a@example.org\nSubject: flood\n".to_vec();
    for i in 0..200_000 {
        flood.extend_from_slice(format!("X-Field-{i}: value\n").as_bytes());
    }
    flood.extend_from_slice(b"\nbody\n");
    let path = dir.write("flood.eml", &flood);
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits {
        max_metadata_bytes: 1 << 20,
        ..ArchiveLimits::default()
    };
    let budget = budget();
    let request = OpenRequest::new(&policy, &limits, &budget);
    assert!(matches!(
        builtin_registry().open_request(&path, &request),
        Err(ArchiveError::LimitExceeded(_))
    ));

    // As many empty parts as entries allowed, and one more.
    let mut parts =
        b"From: a@example.org\nMIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=b\n\n"
            .to_vec();
    for _ in 0..101 {
        parts.extend_from_slice(b"--b\n\n");
    }
    parts.extend_from_slice(b"--b--\n");
    let path = dir.write("parts.eml", &parts);
    let limits = ArchiveLimits {
        max_entries: 100,
        ..ArchiveLimits::default()
    };
    let request = OpenRequest::new(&policy, &limits, &budget);
    assert!(matches!(
        builtin_registry().open_request(&path, &request),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

#[test]
fn mail_is_detected_by_content_and_text_that_only_looks_like_it_is_not() {
    for (name, format) in [
        ("unicode.eml", "eml"),
        ("page.mht", "mht"),
        ("mailbox.mbox", "mbox"),
        ("winmail.dat", "tnef"),
    ] {
        let bytes = std::fs::read(fixture(name)).unwrap();
        let dir = Folder::new();
        // Without its extension, the content alone tells the variant; a
        // saved page says so in its header.
        let path = dir.write("saved", &bytes);
        let doc = open(&path, &budget(), None).unwrap();
        assert_eq!(doc.capabilities().format.id, format, "{name}");
    }
    let dir = Folder::new();
    let path = dir.write("notes.txt", b"Name: value\nOther: thing\n\ntext\n");
    assert!(open(&path, &budget(), None).is_err());
    // A message named .eml whose header has no field only mail has is
    // still opened by its name.
    let path = dir.write("short.eml", b"X-Note: hello\n\nbody\n");
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "eml");
    assert_eq!(paths(&doc), ["Message.txt"]);
}
