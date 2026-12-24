//! Game engine archives as files, inside other files, and with other files
//! inside them.
use super::*;
use crate::archive::engines::tests::fixture;

fn bytes(name: &str) -> Vec<u8> {
    fs::read(fixture(name)).unwrap()
}

const FILES: [(&str, &str); 10] = [
    ("godot3.6.pck", "godot-pck"),
    ("godot4.8.pck", "godot-pck"),
    ("renpy2.rpa", "renpy"),
    ("renpy3.rpa", "renpy"),
    ("xp.rgssad", "rpg-maker"),
    ("ace.rgss3a", "rpg-maker"),
    ("v4-zlib.mpq", "mpq"),
    ("v4-later.mpq", "mpq"),
    ("starcraft2.mpq", "mpq"),
    ("warcraft3.w3x", "mpq"),
];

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

/// The index and the data of an RPA-1.0 are two files, and inside an archive
/// the data is found beside the index too.
#[test]
fn an_index_of_renpy_finds_its_data_in_the_archive_around_it() {
    let (index, data) = (bytes("renpy1.rpi"), bytes("renpy1.rpa"));
    let folder = Folder::new();
    let path = folder.write(
        "outer.zip",
        &zip(&[("game/Script.rpi", &index), ("game/script.RPA", &data)]),
    );
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "game/Script.rpi"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.format.id, "renpy");
    let big = read_entry(&doc, entry(&doc, "data/big.bin")).unwrap();
    assert_eq!(big.len(), 5000);

    let path = folder.write("alone.zip", &zip(&[("script.rpi", &index)]));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let error = nested(&parent, entry(&parent, "script.rpi"), &traversal, None).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::MissingSidecar { reference, .. } if reference == "script.rpa"),
        "{error:?}"
    );
}
