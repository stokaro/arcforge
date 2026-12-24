//! ASAR archives inside other files.
use super::*;

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/asar")
        .join(name);
    fs::read(path).unwrap()
}

#[test]
fn an_asar_archive_opens_inside_a_zip() {
    let folder = Folder::new();
    let path = folder.write("app.zip", &zip(&[("app.asar", &fixture("app.asar"))]));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "app.asar"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.provider, "asar-rs");
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    let read = read_entry(&doc, entry(&doc, "lib/deep/er/lines.txt")).unwrap();
    assert_eq!(read.len(), 6190);
}

/// The files beside the archive are looked for only on a disk. They are named
/// with that reason, and the others are read.
#[test]
fn an_asar_archive_inside_a_zip_names_the_files_beside_it() {
    let folder = Folder::new();
    let addon = fixture("unpacked.asar.unpacked/native/addon.node");
    let path = folder.write(
        "app.zip",
        &zip(&[
            ("app.asar", &fixture("unpacked.asar")),
            ("app.asar.unpacked/native/addon.node", &addon),
        ]),
    );
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "app.asar"), &traversal, None).unwrap();
    assert!(
        doc.warnings[0].contains("2 files belong to the folder “app.asar.unpacked”"),
        "{:?}",
        doc.warnings
    );
    let error = read_entry(&doc, entry(&doc, "native/addon.node")).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(text) if text.contains("a file of its own")),
        "{error:?}"
    );
    assert_eq!(read_entry(&doc, entry(&doc, "main.js")).unwrap().len(), 32);
}
