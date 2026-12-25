//! The text of messages that is in their RTF (#1042).

use super::*;
use crate::archive::outlook::charset::Charset;
use crate::archive::outlook::database::Fault;
use crate::archive::outlook::rtf::{Origin, Original, origin};

const PAGE: &str = "\u{feff}<html><head><style>p {margin:0}\r\n/* План */</style></head><body>\
    <p>Привет&nbsp;<a href=\"https://example.com/?a=1&amp;b=\\\">link</a>日本 café €\u{1f600}—“x”\t</p>\r\n\
    </body></html>";

fn parts(snapshot: &ArchiveSnapshot, message: &str) -> Vec<String> {
    let folder = format!("Rich/{message}/");
    names(snapshot)
        .iter()
        .filter_map(|name| name.strip_prefix(&folder).map(Into::into))
        .collect()
}

fn made(rtf: &[u8], step: usize) -> Result<String, String> {
    let mut found = Vec::new();
    let mut each = |bytes: &[u8]| {
        found.extend_from_slice(bytes);
        Ok(())
    };
    let mut original = Original::new(origin(rtf).unwrap(), Charset::DEFAULT);
    let done = rtf
        .chunks(step)
        .try_for_each(|part| original.feed(part, &mut each))
        .and_then(|()| original.finish(&mut each));
    match done {
        Ok(_) => Ok(String::from_utf8(found).unwrap()),
        Err(Fault::Damaged(problem)) => Err(problem),
        Err(Fault::Stop(error)) => panic!("{error}"),
    }
}

/// pffexport wrote the RTF, and the HTML and the text are those that the
/// generator put into it.
#[test]
fn the_rtf_of_a_message_is_a_file_and_what_it_was_made_from_another() {
    let snapshot = direct("rich.pst");
    let manifest = std::fs::read_to_string(fixture("manifest.txt")).unwrap();
    let mut recorded = 0;
    for line in manifest.lines() {
        let Some(part) = line.strip_prefix("part rich.pst ") else {
            continue;
        };
        let mut fields = part.splitn(3, ' ');
        let mut field = || fields.next().unwrap();
        let (size, hash, name) = (field(), field(), field());
        let entry = entry(&snapshot, name);
        let bytes = read(&snapshot, entry.id).unwrap();
        assert_eq!(bytes.len().to_string(), size, "{name}");
        assert_eq!(format!("{:x}", Sha256::digest(&bytes)), hash, "{name}");
        if name.ends_with(".rtf") {
            assert_eq!(entry.container.size, Some(bytes.len() as u64));
            assert_eq!(entry.container.codec.as_deref(), Some("LZFu"), "{name}");
            recorded += 1;
        }
    }
    assert_eq!(recorded, 5);
    let found = |message| parts(&snapshot, message);
    assert_eq!(found("0001 Only RTF"), ["Headers.txt", "Message.rtf"]);
    let all = ["Headers.txt", "Message.txt", "Message.html", "Message.rtf"];
    assert_eq!(found("0002 HTML inside"), all);
    assert_eq!(
        found("0003 Text inside"),
        ["Headers.txt", "Message.txt", "Message.rtf"]
    );
    assert_eq!(text(&snapshot, "Rich/0002 HTML inside/Message.html"), PAGE);
    assert_eq!(
        text(&snapshot, "Rich/0003 Text inside/Message.txt"),
        "Первая {ё}\r\na \\ b\r\n"
    );
    // HTML of its own is what the message has.
    let own = "Rich/0004 Both/Message.html";
    assert_eq!(text(&snapshot, own), "<p>Own page</p>\r\n");
    let stored = entry(&snapshot, "Rich/0005 Stored/Message.rtf");
    assert_eq!(stored.container.codec.as_deref(), Some("stored"));
    assert_eq!(
        read(&snapshot, stored.id).unwrap(),
        read(
            &snapshot,
            entry(&snapshot, "Rich/0001 Only RTF/Message.rtf").id
        )
        .unwrap()
    );
    let report = test(&snapshot);
    assert!(matches!(report.outcome, TestOutcome::Verified));
}

#[test]
fn info_says_that_a_page_was_inside_the_rtf() {
    let snapshot = direct("rich.pst");
    let contents = |name| {
        let id = entry(&snapshot, name).id;
        detail(&snapshot, Some(id), "Contents")
    };
    let page = contents("Rich/0002 HTML inside/Message.html").unwrap();
    assert!(page.contains("HTML") && page.contains("only inside the RTF"));
    let plain = contents("Rich/0003 Text inside/Message.txt").unwrap();
    assert!(plain.contains("text") && plain.contains("only inside the RTF"));
    assert_eq!(contents("Rich/0004 Both/Message.html"), None);
}

#[test]
fn rtf_that_outlook_did_not_make_has_no_original() {
    for (rtf, expected) in [
        (
            &br"{\rtf1\ansi\ansicpg1252\fromhtml1 \deff0"[..],
            Some(Origin::Html),
        ),
        (br"{\rtf1\ansi\fromtext \deff0", Some(Origin::Text)),
        (b"{\\rtf1\r\n\\ansi\r\n\\fromtext\r\n", Some(Origin::Text)),
        (br"{\rtf1\ansi\deff0 text \fromhtml1 ", None),
        (br"{\rtf1\a\b\c\d\e\f\g\h\i\j\fromhtml1 ", None),
        (br"{\rtf1\ansi\'41\fromhtml1 ", None),
        (br"{\rtf\fromhtml1 ", None),
        (br"{\rtf1", None),
        (b"", None),
    ] {
        assert_eq!(origin(rtf), expected, "{}", rtf.escape_ascii());
    }
}

#[test]
fn text_is_the_same_however_the_rtf_is_cut() {
    let html = |body: &str| format!("{{\\rtf1\\ansi\\ansicpg1252\\fromhtml1 {body}}}");
    for (rtf, expected) in [
        // The rules for a group end with it.
        (html(r"a{\htmlrtf b{\htmlrtf0 c}d}e"), "ace"),
        (html(r"{\*\htmltag84 &lt;}\htmlrtf <\htmlrtf0 b"), "&lt;b"),
        (html(r"{\*\unknown x{\*\htmltag84 y}}z"), "z"),
        (html(r"{\pict\bin5 {}}{\}b"), "b"),
        // What stands for a Unicode character is left out, up to the group.
        (html(r"\uc2\u233 ab\uc1\u233 \'e9{\u233 }x\u233"), "éééxé"),
        (html(r"\u-10179 ?x"), "\u{fffd}x"),
        (html(r"{\u-10179 }{\u-8704 }"), "\u{1f600}"),
        (
            html(r"well\emdash-known\~x\_y"),
            "well—-known\u{a0}x\u{ad}y",
        ),
        (html(r"\'e9\'zz\unknownword12 b"), "ézzb"),
        (html("a\r\nb\\\r\nc"), "ab\r\nc"),
    ] {
        for step in [1, 2, 3, 7, 4096] {
            let found = made(rtf.as_bytes(), step).unwrap();
            assert_eq!(found, expected, "{rtf} in parts of {step}");
        }
    }
    let deep = format!("{{\\rtf1\\fromtext {}", "{".repeat(100_000));
    let problem = made(deep.as_bytes(), 4096).unwrap_err();
    assert!(problem.contains("too many groups"), "{problem}");
}
