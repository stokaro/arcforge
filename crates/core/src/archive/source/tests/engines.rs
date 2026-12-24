//! Game engine archives as files, inside other files, and with other files
//! inside them.
use super::*;
use crate::archive::engines::tests::fixture;

fn bytes(name: &str) -> Vec<u8> {
    fs::read(fixture(name)).unwrap()
}

const FILES: [(&str, &str); 14] = [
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
    ("unityfs-lz4.bundle", "unity"),
    ("old.unityraw", "unity"),
    ("old.unity3d", "unity"),
    ("web.data", "unity"),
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
        let largest = doc.entries.iter().max_by_key(|entry| entry.size).unwrap();
        assert!(largest.size > 4000, "{name}");
        let read = read_entry(&doc, largest.id).unwrap();
        assert_eq!(read.len() as u64, largest.size, "{name}");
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

/// The data of a web build has a bundle in it, and web servers often have the
/// data in gzip.
#[test]
fn a_unity_bundle_opens_inside_the_data_of_a_web_build() {
    let folder = Folder::new();
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), Default::default());
    encoder.write_all(&bytes("web.data")).unwrap();
    let path = folder.write("game.data.gz", &encoder.finish().unwrap());
    let traversal = budget();
    let outer = open(&path, &traversal, None).unwrap();
    let data = nested(&outer, outer.entries[0].id, &traversal, None).unwrap();
    assert_eq!(data.capabilities.format.id, "unity");
    let doc = nested(&data, entry(&data, "data.unity3d"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.format.id, "unity");
    let big = read_entry(&doc, entry(&doc, "CAB-data_big.bin")).unwrap();
    assert_eq!(big.len(), 5000);
}
