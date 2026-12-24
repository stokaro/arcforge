//! Game archives inside other files, and with other files inside them.
use super::*;
use crate::archive::games::tests::{input, research};

fn fixture(name: &str) -> Vec<u8> {
    fs::read(research(name)).unwrap()
}

/// The numbered files are found beside the list in the archive around it, in
/// the same folder and whatever their case.
#[test]
fn a_vpk_opens_inside_a_zip_with_the_numbered_files_beside_it() {
    let folder = Folder::new();
    let [list, first, second] = ["v2_dir.vpk", "v2_000.vpk", "v2_001.vpk"].map(fixture);
    let path = folder.write(
        "outer.zip",
        &zip(&[
            ("v2_000.vpk", b"another file with this name"),
            ("game/V2_000.vpk", &first),
            ("game/v2_dir.vpk", &list),
            ("game/v2_001.VPK", &second),
        ]),
    );
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "game/v2_dir.vpk"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.format.id, "vpk");
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert_eq!(doc.source_files(), Vec::<PathBuf>::new());
    for name in ["text/readme.txt", "data/big.bin"] {
        assert_eq!(read_entry(&doc, entry(&doc, name)).unwrap(), input(name));
    }
}

#[test]
fn a_vpk_inside_a_zip_names_the_numbered_file_that_is_missing() {
    let folder = Folder::new();
    let [list, first] = ["v2_dir.vpk", "v2_000.vpk"].map(fixture);
    let path = folder.write(
        "outer.zip",
        &zip(&[("v2_dir.vpk", &list), ("v2_000.vpk", &first)]),
    );
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "v2_dir.vpk"), &traversal, None).unwrap();
    assert!(
        doc.warnings[0].contains("“v2_001.vpk”"),
        "{:?}",
        doc.warnings
    );
    let name = "text/readme.txt";
    assert_eq!(read_entry(&doc, entry(&doc, name)).unwrap(), input(name));
    let error = read_entry(&doc, entry(&doc, "data/big.bin")).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(text) if text.contains("“v2_001.vpk”, which is missing")),
        "{error:?}"
    );
}
