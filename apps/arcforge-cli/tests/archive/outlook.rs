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
