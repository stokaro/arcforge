//! Outlook files from the CLI, against what libpff extracted.
use super::arj_chm::{extracts_as_recorded, old_fixture};
use super::*;

fn sample(name: &str) -> PathBuf {
    old_fixture("outlook", name)
}

/// Both encodings, the layout of Outlook 97 to 2002 (#1040), and offline
/// copies of a mailbox (#1041).
#[test]
fn stores_list_test_and_extract() {
    for (name, format, layout) in [
        ("unicode-permute.pst", "pst", "Unicode, since Outlook 2003"),
        ("unicode-cyclic.pst", "pst", "Unicode, since Outlook 2003"),
        (
            "ansi-permute.pst",
            "pst-ansi",
            "ANSI, of Outlook 97 to 2002",
        ),
        ("unicode-permute.ost", "ost", "Unicode, since Outlook 2003"),
        (
            "large-pages.ost",
            "ost-2013",
            "Unicode with 4 KiB pages, since Outlook 2013",
        ),
    ] {
        let path = sample(name);
        let info = success(cli("info", &path, &["--json"]));
        assert_eq!(info["data"]["format"], format, "{info}");
        let text = String::from_utf8_lossy(&cli("info", &path, &[]).stdout).into_owned();
        assert!(text.contains(&format!("Layout: {layout}\n")), "{text}");
        let report = cli("test", &path, &[]);
        assert_eq!(report.status.code(), Some(0), "{name}");
        extracts_as_recorded("outlook", name);
    }
}

/// What cannot be read is named, the rest is written, and the exit code says
/// that something is missing.
#[test]
fn an_extraction_names_the_attachments_that_the_store_does_not_have() {
    let fixture = Fixture::new();
    let out = fixture.0.join("out");
    let output = cli(
        "extract",
        &sample("items.pst"),
        &["-o", out.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(11));
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        text.contains("Extraction finished without 2 entries that ArcForge cannot read."),
        "{text}"
    );
    for reason in ["linked.doc", "ArcForge does not open links", "nothing.txt"] {
        assert!(text.contains(reason), "{text}");
    }
    let sent = out.join("Sent Items/0001 Sent");
    assert!(sent.join("drawing").exists());
    assert!(!sent.join("linked.doc").exists());
    let contact = out.join("Contacts/0001 Reader Example/Properties.txt");
    let contact = fs::read_to_string(contact).unwrap();
    assert!(contact.contains("Email address: reader@example.com\r\n"));
}

/// The password is no key, so it is not asked for.
#[test]
fn a_store_with_a_password_opens_with_a_notice() {
    let text = String::from_utf8_lossy(&cli("info", &sample("items.pst"), &[]).stdout).into_owned();
    let notice = "This file has an Outlook password. Its contents are not encrypted.";
    assert!(text.contains(notice), "{text}");
}

/// Messages become mail files with the folders of the store (#1043). An
/// export that has all of the store ends with 0, also when the store itself
/// does not have an attachment.
#[test]
fn messages_are_exported_into_a_folder() {
    let fixture = Fixture::new();
    let out = fixture.0.join("mail");
    fs::create_dir(&out).unwrap();
    let to = ["--directory", out.to_str().unwrap()];
    let report = success(cli(
        "export message",
        &sample("items.pst"),
        &[&to[..], &["--json"]].concat(),
    ));
    assert_eq!(report["kind"], "export-message");
    let note = report["data"]["note"].as_str().unwrap();
    assert!(
        note.contains("not the message as it was received"),
        "{note}"
    );
    let report = &report["data"]["report"];
    assert_eq!(report["planned"], 3);
    let files = report["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    for file in files {
        let path = out.join(file["path"].as_str().unwrap());
        let size = fs::metadata(&path).unwrap().len();
        assert_eq!(file["bytes_written"], size, "{file}");
    }
    assert_eq!(files[1]["kind"], "a contact");
    let sent = fs::read_to_string(out.join("Sent Items/0001 Sent.eml")).unwrap();
    assert!(sent.contains("\r\nBcc: \"Third Reader\" <third@example.com>\r\n"));

    // Again: the files that are there stay, and the new ones get other names.
    let output = cli("export message", &sample("items.pst"), &to);
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(text.starts_with("Wrote 3 of 3 messages to "), "{text}");
    for line in [
        "\nRebuilt from an Outlook file.",
        "\n  This is an appointment and not a message. Its own fields, such as times, are not in the EML file.\n",
        "\n  The store has no headers for it. They are made from its other properties.\n",
        "\n  nothing.txt: The store has no contents for this attachment.\n",
    ] {
        assert!(text.contains(line), "{line:?} in {text}");
    }
    assert_eq!(
        fs::read_to_string(out.join("Sent Items/0001 Sent.eml")).unwrap(),
        sent
    );
    assert_eq!(fs::read_dir(out.join("Sent Items")).unwrap().count(), 2);
}

#[test]
fn one_message_is_exported_by_its_id_or_path() {
    let fixture = Fixture::new();
    let store = sample("export.pst");
    let listing = success(cli("list", &store, &["--json"]));
    let id = |name: &str| {
        let entries = listing["data"]["entries"].as_array().unwrap();
        let found = entries
            .iter()
            .find(|entry| entry["name"]["display"] == name);
        found.unwrap_or_else(|| panic!("{name}: {listing}"))["id"].to_string()
    };
    let file = fixture.0.join("page.eml");
    let to = file.to_str().unwrap();
    let export = |args: &[&str]| cli("export message", &store, args);
    let page = id("Inbox/0003 Page");
    let output = export(&["--entry", &page, "-o", to]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let first = fs::read(&file).unwrap();
    assert!(first.windows(9).any(|text| text == b"image/png"));
    // It does not replace a file.
    let output = export(&["--entry", &page, "-o", to]);
    assert_eq!(output.status.code(), Some(4));
    assert_eq!(fs::read(&file).unwrap(), first);
    let other = fixture.0.join("other.eml");
    let output = export(&[
        "--include",
        "Inbox/0003 Page",
        "-o",
        other.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(fs::read(&other).unwrap(), first);

    let none = fixture.0.join("none.eml");
    let to = none.to_str().unwrap();
    for (args, reason) in [
        (vec!["-o", to], "one file can have only one message"),
        (
            vec!["--entry", &id("Inbox/0003 Page/image1.png"), "-o", to],
            "Only parts of a message are selected",
        ),
    ] {
        let output = export(&args);
        assert_eq!(output.status.code(), Some(4), "{output:?}");
        let text = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(text.contains(reason), "{text}");
    }
    // One of the two places has to be given.
    assert_eq!(export(&[]).status.code(), Some(2));
    assert_eq!(
        export(&["-o", to, "--directory", "."]).status.code(),
        Some(2)
    );
    assert!(!none.exists());
    let output = cli(
        "export message",
        &old_fixture("thebat", "messages.tbb"),
        &["-o", to],
    );
    assert_eq!(output.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&output.stderr).contains("extract them"));
}

#[test]
fn an_export_from_a_damaged_store_says_what_is_missing() {
    let fixture = Fixture::new();
    let mut bytes = fs::read(sample("export.pst")).unwrap();
    // The second picture has a block of its own in the store.
    let picture = extracted(&fixture, "Inbox/0003 Page/image2.png");
    let at = bytes
        .windows(200)
        .position(|window| window == &picture[..200]);
    bytes[at.unwrap()] ^= 1;
    let store = fixture.0.join("damaged.pst");
    fs::write(&store, bytes).unwrap();
    let out = fixture.0.join("mail");
    fs::create_dir(&out).unwrap();
    let output = cli(
        "export message",
        &store,
        &["--directory", out.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(11), "{output:?}");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(text.starts_with("Wrote 10 of 10 messages to "), "{text}");
    assert!(text.contains("\n  Not read: image2.png: "), "{text}");
    let last = "\nExport finished without what ArcForge cannot read in this file.\n";
    assert!(text.ends_with(last), "{text}");
}

/// The store has 8-bit text without its code page.
#[test]
fn text_without_an_encoding_is_named_as_a_guess_and_can_be_chosen() {
    let fixture = Fixture::new();
    let store = sample("pages.pst");
    let shown = |output: Output| String::from_utf8_lossy(&output.stdout).into_owned();
    let list = shown(cli("list", &store, &[]));
    assert!(list.contains("\tProvisional\tInbox/0001 Ïëàí\n"), "{list}");
    let encoding = ["--filename-encoding", "windows-1251"];
    let list = shown(cli("list", &store, &encoding));
    assert!(list.contains("\tResolved\tInbox/0001 План\n"), "{list}");

    let export = |folder: &str, more: &[&str]| {
        let out = fixture.0.join(folder);
        fs::create_dir(&out).unwrap();
        let to = ["--directory", out.to_str().unwrap()];
        let output = cli("export message", &store, &[&to[..], more].concat());
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        shown(output)
    };
    let note = "\n  Message.txt: the store does not record the encoding. Letters that are not ASCII are read as windows-1252, a guess, because no message names one.\n";
    let text = export("guessed", &[]);
    assert!(text.contains(note), "{text}");
    let text = export("chosen", &encoding);
    assert!(!text.contains("a guess"), "{text}");
    let mail = fs::read_to_string(fixture.0.join("chosen/Inbox/0001 План.eml")).unwrap();
    // "Привет." and a line end, as UTF-8 in base64.
    assert!(mail.contains("\r\n0J/RgNC40LLQtdGCLg0K\r\n"), "{mail}");

    let out = fixture.0.join("files");
    let to = ["-o", out.to_str().unwrap()];
    let output = cli("extract", &store, &[&to[..], &encoding].concat());
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = fs::read_to_string(out.join("Inbox/0001 План/Message.txt")).unwrap();
    assert_eq!(text, "Привет.\r\n");
}

fn extracted(fixture: &Fixture, name: &str) -> Vec<u8> {
    let out = fixture.0.join("whole");
    let output = cli(
        "extract",
        &sample("export.pst"),
        &["-o", out.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    fs::read(out.join(name)).unwrap()
}
