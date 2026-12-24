//! InstallShield files inside other files, and other files inside them.
use super::*;

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/installshield")
        .join(name);
    fs::read(path).unwrap()
}

#[test]
fn an_installshield_3_archive_opens_inside_a_zip() {
    let folder = Folder::new();
    let path = folder.write("outer.zip", &zip(&[("DATA.Z", &fixture("medium.Z"))]));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "DATA.Z"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.provider, "installshield-rs");
    let read = read_entry(&doc, entry(&doc, "README.txt")).unwrap();
    assert_eq!(read.len(), 407);
}

/// The other files of a set are found beside it in the archive around it,
/// in the same folder and whatever their case.
#[test]
fn an_installshield_cabinet_opens_inside_a_zip_with_the_files_beside_it() {
    let folder = Folder::new();
    let [header, first, second] =
        ["data1.hdr", "data1.cab", "data2.cab"].map(|name| fixture(&format!("v7/{name}")));
    let wrong = fixture("v5/data2.cab");
    let path = folder.write(
        "outer.zip",
        &zip(&[
            ("data2.cab", &wrong),
            ("Disk1/data1.hdr", &header),
            ("Disk1/DATA1.CAB", &first),
            ("Disk1/Data2.cab", &second),
            ("Disk2/data1.cab", &wrong),
        ]),
    );
    for selected in ["Disk1/data1.hdr", "Disk1/DATA1.CAB", "Disk1/Data2.cab"] {
        let traversal = budget();
        let parent = open(&path, &traversal, None).unwrap();
        let doc = nested(&parent, entry(&parent, selected), &traversal, None).unwrap();
        assert_eq!(doc.capabilities.format.id, "installshield-cab");
        assert!(doc.warnings.is_empty(), "{selected}: {:?}", doc.warnings);
        assert_eq!(doc.source_files(), Vec::<PathBuf>::new());
        for (name, size) in [
            ("Program_Files/lines.txt", 5050),
            ("Program_Files/data/noise.bin", 3072),
            ("Program_Files/data/small.txt", 12),
        ] {
            let read = read_entry(&doc, entry(&doc, name)).unwrap();
            assert_eq!(read.len(), size, "{selected} {name}");
        }
    }
}

/// Nothing can be chosen for a file that is missing inside an archive, so
/// the set opens with what is there.
#[test]
fn an_installshield_cabinet_inside_a_zip_names_the_volume_that_is_missing() {
    let folder = Folder::new();
    let [header, first] = ["data1.hdr", "data1.cab"].map(|name| fixture(&format!("v7/{name}")));
    let path = folder.write(
        "outer.zip",
        &zip(&[("data1.hdr", &header), ("data1.cab", &first)]),
    );
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "data1.hdr"), &traversal, None).unwrap();
    assert!(doc.warnings[0].contains("“data2.cab” is missing"));
    let read = read_entry(&doc, entry(&doc, "Program_Files/lines.txt")).unwrap();
    assert_eq!(read.len(), 5050);
    for name in [
        "Program_Files/data/noise.bin",
        "Program_Files/data/small.txt",
    ] {
        let error = read_entry(&doc, entry(&doc, name)).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if text.contains("“data2.cab” is missing")),
            "{name}: {error:?}"
        );
    }
    // Without its header, a volume is named for what it is.
    let path = folder.write("volume.zip", &zip(&[("data1.cab", &first)]));
    let parent = open(&path, &traversal, None).unwrap();
    let error = nested(&parent, entry(&parent, "data1.cab"), &traversal, None).unwrap_err();
    assert!(error.to_string().contains("“data1.hdr”"), "{error:?}");
}
