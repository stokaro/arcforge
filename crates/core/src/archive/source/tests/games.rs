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

/// Lump 40 of a Source map is a ZIP that is stored as it is, so it opens where
/// it is, without a copy.
#[test]
fn the_zip_inside_a_source_map_opens_in_place() {
    let folder = Folder::new();
    let map = fixture("source.bsp");
    let path = folder.write("map.bsp", &map);
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    assert_eq!(parent.capabilities.format.id, "bsp");
    let decoded = traversal.remaining_decoded();
    let doc = nested(&parent, entry(&parent, "40-pakfile.zip"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.format.id, "zip");
    assert_eq!(traversal.remaining_decoded(), decoded);
    let name = "text/readme.txt";
    assert_eq!(read_entry(&doc, entry(&doc, name)).unwrap(), input(name));

    // The map inside a ZIP, and the ZIP inside the map.
    let path = folder.write("outer.zip", &zip(&[("maps/map.bsp", &map)]));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "maps/map.bsp"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.format.id, "bsp");
    let inner = nested(&doc, entry(&doc, "40-pakfile.zip"), &traversal, None).unwrap();
    assert_eq!(
        read_entry(&inner, entry(&inner, name)).unwrap(),
        input(name)
    );
}

/// The files in the ZIP of a compressed map are packed with LZMA one by one.
#[test]
fn the_zip_inside_a_compressed_source_map_opens() {
    let traversal = budget();
    let parent = open(&research("source-lzma.bsp"), &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "40-pakfile.zip"), &traversal, None).unwrap();
    for name in ["text/readme.txt", "data/big.bin"] {
        assert_eq!(read_entry(&doc, entry(&doc, name)).unwrap(), input(name));
    }
}

/// A VP inside a ZIP, and an archive inside the VP.
#[test]
fn a_vp_opens_inside_a_zip_and_a_zip_inside_a_vp() {
    let folder = Folder::new();
    let path = folder.write("outer.zip", &zip(&[("mod/a.vp", &fixture("sample.vp"))]));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "mod/a.vp"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.format.id, "freespace-vp");
    let name = "data/text/readme.txt";
    assert_eq!(
        read_entry(&doc, entry(&doc, name)).unwrap(),
        input("text/readme.txt")
    );

    // A list of one file, which is a ZIP.
    let inner = zip(&[("a.txt", b"inside")]);
    let mut vp = b"VPVP\x02\0\0\0".to_vec();
    vp.extend((16 + inner.len() as u32).to_le_bytes());
    vp.extend(1_u32.to_le_bytes());
    vp.extend(&inner);
    vp.extend(16_u32.to_le_bytes());
    vp.extend((inner.len() as u32).to_le_bytes());
    vp.extend(b"inner.zip".iter().chain(&[0; 27]));
    let path = folder.write("outer.vp", &vp);
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let decoded = traversal.remaining_decoded();
    let doc = nested(&parent, entry(&parent, "inner.zip"), &traversal, None).unwrap();
    assert_eq!(traversal.remaining_decoded(), decoded);
    assert_eq!(read_entry(&doc, entry(&doc, "a.txt")).unwrap(), b"inside");
}

/// A format without a signature is found inside another archive as well, and a
/// file that only starts like it is none.
#[test]
fn a_zanzarah_pak_opens_inside_a_zip_by_its_list() {
    let folder = Folder::new();
    let pak = fixture("zanzarah.pak");
    let path = folder.write(
        "outer.zip",
        &zip(&[
            ("data", &pak),
            ("cut", &pak[..pak.len() - 1]),
            ("big", &fixture("homeworld-lzss.big")),
        ]),
    );
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    for (inside, format) in [("data", "zanzarah"), ("big", "homeworld-big")] {
        let doc = nested(&parent, entry(&parent, inside), &traversal, None).unwrap();
        assert_eq!(doc.capabilities.format.id, format);
        let name = "data/big.bin";
        assert_eq!(read_entry(&doc, entry(&doc, name)).unwrap(), input(name));
    }
    assert!(nested(&parent, entry(&parent, "cut"), &traversal, None).is_err());
}

/// The data file is found beside the catalog in the archive around it. A file
/// of the catalog that is packed once more opens where it is, masked or not.
#[test]
fn a_catalog_opens_inside_a_zip_and_a_packed_file_inside_the_catalog() {
    let folder = Folder::new();
    let packed = fixture("masked.pck");
    let mask = packed[0] ^ 0xc8;
    let plain: Vec<u8> = packed[1..].iter().map(|byte| byte ^ mask).collect();
    let list = format!(
        "x.dat\ntypes/masked.pck {}\ntypes/plain.pck {}\n",
        packed.len(),
        plain.len()
    );
    let list: Vec<u8> = (0xdb_u8..=0xff)
        .chain(0..)
        .zip(list.bytes())
        .map(|(mask, byte)| byte ^ mask)
        .collect();
    let data: Vec<u8> = [&packed[..], &plain]
        .concat()
        .iter()
        .map(|byte| byte ^ 0x33)
        .collect();
    let path = folder.write(
        "outer.zip",
        &zip(&[
            ("x.dat", b"another file"),
            ("mod/07.cat", &list),
            ("mod/07.DAT", &data),
            ("alone/07.cat", &list),
        ]),
    );
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let catalog = nested(&parent, entry(&parent, "mod/07.cat"), &traversal, None).unwrap();
    assert_eq!(catalog.capabilities.format.id, "egosoft-cat");
    for (name, format, inside) in [
        ("types/masked.pck", "egosoft-pck", "masked.txt"),
        ("types/plain.pck", "gzip", "plain.txt"),
    ] {
        let doc = nested(&catalog, entry(&catalog, name), &traversal, None).unwrap();
        assert_eq!(doc.capabilities.format.id, format);
        let text = read_entry(&doc, entry(&doc, inside)).unwrap();
        assert_eq!(text, input("text/readme.txt"));
    }
    let error = nested(&parent, entry(&parent, "alone/07.cat"), &traversal, None)
        .err()
        .unwrap();
    assert!(
        matches!(&error, ArchiveError::Unsupported(text) if text.contains("“07.dat”, which is not beside it")),
        "{error:?}"
    );
}
