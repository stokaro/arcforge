//! Outlook files as files and inside other files.
use super::*;
use crate::archive::outlook::tests::fixture;

fn bytes(name: &str) -> Vec<u8> {
    fs::read(fixture(name)).unwrap()
}

const FILES: [(&str, &str); 5] = [
    ("unicode-permute.pst", "pst"),
    ("unicode-cyclic.pst", "pst"),
    ("ansi-permute.pst", "pst-ansi"),
    ("unicode-permute.ost", "ost"),
    ("large-pages.ost", "ost-2013"),
];

#[test]
fn a_store_is_found_by_its_contents() {
    let folder = Folder::new();
    for (name, format) in FILES {
        let path = folder.write("test.bin", &bytes(name));
        let found = detect_file(&path, &budget()).unwrap();
        let default = found.default.map(|at| &found.interpretations[at]).unwrap();
        assert_eq!(default.format, format, "{name}: {found:?}");
        assert_eq!(default.confidence, Confidence::Signature);
        assert_eq!(found.interpretations.len(), 1, "{name}: {found:?}");
    }
    let path = folder.write("mail.pst", b"no store of any program");
    let found = detect_file(&path, &budget()).unwrap();
    assert!(found.interpretations.is_empty(), "{found:?}");
}

/// A stored entry is read in place, and an attachment of the store can be an
/// archive again.
#[test]
fn a_store_opens_inside_a_zip() {
    let folder = Folder::new();
    for (name, format) in FILES {
        let path = folder.write("outer.zip", &zip(&[(name, &bytes(name))]));
        let traversal = budget();
        let parent = open(&path, &traversal, None).unwrap();
        let doc = nested(&parent, entry(&parent, name), &traversal, None).unwrap();
        assert_eq!(doc.capabilities.format.id, format);
        let data = entry(&doc, "Входящие/0002 RE_ Plan 1_2/data.bin");
        assert_eq!(read_entry(&doc, data).unwrap().len(), 20_000, "{name}");
    }
}
