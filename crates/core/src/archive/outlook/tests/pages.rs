//! Text whose encoding the store does not record, and messages that have less
//! than they say.

use super::*;
use crate::archive::{
    ArchiveCapability, ExtractionLimits, ExtractionSelection, RebuiltMessage, message_files,
};

fn chosen(name: &str, encoding: FilenameEncoding) -> ArchiveSnapshot {
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(encoding),
            ..FilenameChoice::default()
        },
        ..FilenamePolicy::default()
    };
    let (limits, cancel) = (ArchiveLimits::default(), CancellationToken::new());
    builtin_registry()
        .open(&fixture(name), &policy, &limits, &cancel)
        .unwrap()
}

/// The file made of a message, with the fields before its first blank line,
/// and what the report says of it.
fn mail(snapshot: &ArchiveSnapshot, name: &str) -> (String, String, RebuiltMessage) {
    let id = entry(snapshot, name).id;
    let selection = ExtractionSelection::Entries([id].into_iter().collect());
    let cancel = CancellationToken::new();
    let files = message_files(snapshot, &selection, &cancel).unwrap();
    let folder = Folder::new();
    let to = folder.write("in", b"").with_file_name("out");
    std::fs::create_dir(&to).unwrap();
    let limits = ExtractionLimits::default();
    let mut report = files
        .write_into(&to, &limits, &cancel, &mut |_| {})
        .unwrap();
    assert_eq!(report.files.len(), 1);
    let text = std::fs::read_to_string(to.join(&report.files[0].path)).unwrap();
    let (header, body) = text.split_once("\r\n\r\n").unwrap();
    (header.into(), body.into(), report.files.remove(0))
}

fn base64_of(text: &str) -> String {
    let mut encoded = Vec::new();
    super::super::eml_header::base64(text.as_bytes(), &mut encoded);
    String::from_utf8(encoded).unwrap()
}

fn warnings<'a>(snapshot: &'a ArchiveSnapshot, name: &str) -> &'a [String] {
    &entry(snapshot, name).warnings
}

#[test]
fn an_empty_text_does_not_hide_the_one_in_the_rtf() {
    let snapshot = direct("gaps.pst");
    for (message, file, expected) in [
        ("0001 Empty text", "Message.txt", "The text.\r\n"),
        ("0002 Zero text", "Message.txt", "The text.\r\n"),
        ("0003 Empty page", "Message.html", "\u{feff}<p>The page</p>"),
    ] {
        let name = format!("Inbox/{message}");
        assert_eq!(text(&snapshot, &format!("{name}/{file}")), expected);
        let (_, body, report) = mail(&snapshot, &name);
        assert!(body.contains(&base64_of(expected)), "{message}: {body}");
        assert!(report.notes().is_empty(), "{report:?}");
    }
    // An RTF that was not made of a text is the only form of this message.
    let shown = names(&snapshot);
    let own: Vec<_> = shown
        .iter()
        .filter_map(|name| name.strip_prefix("Inbox/0004 Own RTF/"))
        .collect();
    assert_eq!(own, ["Headers.txt", "Message.rtf"]);
    let (header, body, _) = mail(&snapshot, "Inbox/0004 Own RTF");
    assert!(header.contains("filename=\"Message.rtf\""), "{header}");
    assert!(!body.is_empty());
}

#[test]
fn a_message_without_the_attachments_that_it_names_says_so() {
    let snapshot = direct("gaps.pst");
    let name = "Inbox/0005 Header only";
    let missing = "says that this message has attachments, and they are not in the file";
    assert!(warnings(&snapshot, name)[0].contains(missing));
    let (header, body, report) = mail(&snapshot, name);
    assert!(report.missing[0].contains(missing), "{report:?}");
    // Someone who has only the file reads it too.
    let part = "filename=\"Not in this file.txt\"";
    assert!(header.contains(part), "{header}");
    assert!(!body.is_empty());
    for other in ["Inbox/0004 Own RTF", "Inbox/0007 Encrypted"] {
        assert!(warnings(&snapshot, other).is_empty(), "{other}");
    }
}

#[test]
fn text_next_to_a_signed_or_encrypted_content_is_named() {
    let snapshot = direct("gaps.pst");
    let (header, _, report) = mail(&snapshot, "Inbox/0007 Encrypted");
    assert!(header.contains("application/pkcs7-mime"), "{header}");
    assert!(report.missing[0].starts_with("Message.txt: the file has only the signed"));
    assert!(report.missing[1].starts_with("Message.html: the file has only the signed"));
    assert_eq!(report.missing.len(), 2);
}

#[test]
fn the_writer_of_a_message_is_not_one_of_its_recipients() {
    let snapshot = direct("gaps.pst");
    let (header, _, _) = mail(&snapshot, "Inbox/0008 Organizer");
    let fields: Vec<_> = header.lines().collect();
    assert!(
        fields.contains(&"To: \"Reader Example\" <reader@example.com>"),
        "{header}"
    );
    assert!(!header.contains("organizer@example.com"), "{header}");
    let list = text(&snapshot, "Inbox/0008 Organizer/Properties.txt");
    assert!(
        list.contains("Originator: Organizer <organizer@example.com>\r\n"),
        "{list}"
    );
    // The only place that has the sender.
    let (header, _, report) = mail(&snapshot, "Inbox/0009 No sender");
    assert!(header.contains("From: \"Organizer\" :;\r\n"), "{header}");
    let note = "Recipients and senders: 1 person has no Internet address in the store. The file has only their name.";
    assert_eq!(report.missing, [note]);
}

#[test]
fn headers_end_at_their_first_blank_line() {
    let snapshot = direct("gaps.pst");
    let (header, _, report) = mail(&snapshot, "Inbox/0010 Two headers");
    assert_eq!(header.matches("Message-ID").count(), 1);
    assert!(!header.contains("inner"), "{header}");
    assert_eq!(
        report.missing,
        [
            "Headers.txt: 1 line is no header field of this message.",
            "Headers.txt: the header ends at a blank line, and 3 lines are after it."
        ]
    );
}

#[test]
fn text_without_a_code_page_is_a_guess_that_the_entry_names() {
    let snapshot = direct("pages.pst");
    // Nothing says which encoding this is.
    let name = "Inbox/0001 Ïëàí";
    let message = entry(&snapshot, name);
    assert_eq!(message.name.state, NameState::Provisional);
    assert_eq!(message.name.provenance, NameProvenance::DetectedEncoding);
    let guess = "read as windows-1252, a guess, because no message names one";
    assert!(message.name.diagnostics[0].contains(guess));
    for file in ["", "/Message.txt", "/Properties.txt"] {
        let shown = warnings(&snapshot, &format!("{name}{file}"));
        assert!(shown[0].contains(guess), "{file}: {shown:?}");
    }
    assert_eq!(
        text(&snapshot, &format!("{name}/Message.txt")),
        "Ïðèâåò.\r\n"
    );
    let (header, _, report) = mail(&snapshot, name);
    assert!(
        report
            .guessed
            .iter()
            .any(|note| note.starts_with("Names and subject:"))
    );
    assert!(
        report
            .guessed
            .iter()
            .any(|note| note.starts_with("Message.txt:") && note.contains(guess))
    );
    assert!(
        report
            .guessed
            .iter()
            .any(|note| note.starts_with("Âíóòðè/Message.txt:")),
        "{report:?}"
    );
    assert!(header.contains(&base64_of("Ïëàí")), "{header}");
    // The page of the Internet form has the same letters as the text.
    let name = "Inbox/0002 План";
    assert_eq!(
        text(&snapshot, &format!("{name}/Message.txt")),
        "Привет.\r\n"
    );
    let shown = warnings(&snapshot, name);
    let hint = "read as windows-1251, a guess from another encoding that the message names";
    assert!(shown[0].contains(hint), "{shown:?}");
    assert_eq!(entry(&snapshot, name).name.state, NameState::Provisional);
    // Its letters are after the part that the list looks at.
    let long = entry(&snapshot, "Inbox/0003 Plan/Message.txt");
    assert!(long.warnings[0].contains("Letters that are not ASCII"));
    assert_eq!(long.container.size, None);
    // Text in ASCII is the same in every encoding.
    for file in ["", "/Message.txt", "/Properties.txt"] {
        let shown = warnings(&snapshot, &format!("Inbox/0004 Plan{file}"));
        assert!(shown.is_empty(), "{file}: {shown:?}");
    }
    let (_, _, report) = mail(&snapshot, "Inbox/0004 Plan");
    assert!(report.guessed.is_empty(), "{report:?}");
    let warning = &snapshot.warnings[0];
    assert!(warning.contains("ArcForge guesses it for"), "{warning}");
}

#[test]
fn the_chosen_encoding_is_for_every_guessed_text() {
    let snapshot = chosen("pages.pst", FilenameEncoding::Windows1251);
    assert!(
        snapshot
            .capabilities()
            .supports(ArchiveCapability::ReinterpretNames)
    );
    let name = "Inbox/0001 План";
    assert_eq!(
        entry(&snapshot, name).name.provenance,
        NameProvenance::UserFallback
    );
    assert!(warnings(&snapshot, name).is_empty());
    assert_eq!(
        text(&snapshot, &format!("{name}/Message.txt")),
        "Привет.\r\n"
    );
    assert_eq!(text(&snapshot, &format!("{name}/данные.txt")), "data\r\n");
    assert_eq!(
        text(&snapshot, &format!("{name}/Внутри/Message.txt")),
        "Ещё.\r\n"
    );
    let list = text(&snapshot, &format!("{name}/Properties.txt"));
    assert!(list.contains("To: Иван <ivan@example.com>\r\n"), "{list}");
    let (header, body, report) = mail(&snapshot, name);
    assert!(header.contains(&base64_of("План")), "{header}");
    assert!(body.contains(&base64_of("Привет.\r\n")), "{body}");
    assert!(report.guessed.is_empty(), "{report:?}");
    let id = entry(&snapshot, name).id;
    assert_eq!(
        detail(&snapshot, Some(id), "Subject").as_deref(),
        Some("План")
    );
    // These bytes are no UTF-8, so the guess stays.
    let snapshot = chosen("pages.pst", FilenameEncoding::Utf8);
    let name = "Inbox/0002 План";
    assert_eq!(
        text(&snapshot, &format!("{name}/Message.txt")),
        "Привет.\r\n"
    );
    assert!(!warnings(&snapshot, name).is_empty());
    // Every text of this store has its encoding.
    let snapshot = direct("unicode-permute.pst");
    assert!(
        !snapshot
            .capabilities()
            .supports(ArchiveCapability::ReinterpretNames)
    );
}

#[test]
fn eight_bit_text_in_rtf_is_never_read_as_16_bit_text() {
    let name = "Inbox/0006 Wide page";
    let snapshot = direct("gaps.pst");
    let page = format!("{name}/Message.html");
    assert_eq!(text(&snapshot, &page), "\u{feff}<p>Ïëàí</p>");
    assert!(warnings(&snapshot, &page)[0].contains("read as windows-1252, a guess"));
    let (_, _, report) = mail(&snapshot, name);
    assert!(report.guessed[0].starts_with("Message.html:"), "{report:?}");
    let snapshot = chosen("gaps.pst", FilenameEncoding::Windows1251);
    assert_eq!(text(&snapshot, &page), "\u{feff}<p>План</p>");
    assert!(mail(&snapshot, name).2.guessed.is_empty());
}
