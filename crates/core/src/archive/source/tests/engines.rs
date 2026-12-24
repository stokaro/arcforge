//! Game engine archives as files, inside other files, and with other files
//! inside them.
use super::*;
use crate::archive::engines::tests::fixture;

fn bytes(name: &str) -> Vec<u8> {
    fs::read(fixture(name)).unwrap()
}

const FILES: [(&str, &str); 2] = [("godot3.6.pck", "godot-pck"), ("godot4.8.pck", "godot-pck")];

/// The name of the file says nothing: other programs use these extensions.
#[test]
fn a_game_archive_is_found_by_its_contents() {
    let folder = Folder::new();
    for (name, format) in FILES {
        let path = folder.write("test.bin", &bytes(name));
        let found = detect_file(&path, &budget()).unwrap();
        let default = found.default.map(|at| &found.interpretations[at]).unwrap();
        assert_eq!(default.format, format, "{name}: {found:?}");
        assert_eq!(default.confidence, Confidence::Signature);
        assert_eq!(found.interpretations.len(), 1, "{name}: {found:?}");
    }
    for name in [
        "game.pck",
        "game.rpa",
        "game.rgssad",
        "game.mpq",
        "x.unity3d",
    ] {
        let path = folder.write(name, b"no package of any engine");
        let found = detect_file(&path, &budget()).unwrap();
        assert!(found.interpretations.is_empty(), "{name}: {found:?}");
    }
}

#[test]
fn a_game_archive_opens_inside_a_zip() {
    let folder = Folder::new();
    for (name, format) in FILES {
        let path = folder.write("outer.zip", &zip(&[(name, &bytes(name))]));
        let traversal = budget();
        let parent = open(&path, &traversal, None).unwrap();
        let doc = nested(&parent, entry(&parent, name), &traversal, None).unwrap();
        assert_eq!(doc.capabilities.format.id, format);
        assert_eq!(
            read_entry(&doc, entry(&doc, "data/big.bin")).unwrap().len(),
            5000
        );
    }
}
