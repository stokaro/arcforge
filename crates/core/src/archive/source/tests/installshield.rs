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

/// The program of a fixture, which does nothing, with a plain list of files.
fn setup(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut bytes = fixture("setup/list.exe");
    bytes.truncate(0x400);
    bytes[0x58 + 60..0x58 + 64].copy_from_slice(&0x200_u32.to_le_bytes());
    for (path, data) in files {
        bytes.extend(format!("file\0{path}\x001.0\0{}\0", data.len()).bytes());
        bytes.extend(*data);
    }
    bytes
}

#[test]
fn an_installshield_setup_is_preferred_to_the_program_around_it() {
    let folder = Folder::new();
    let path = folder.write("setup.exe", &setup(&[("a.txt", b"text")]));
    let detected = detect_file(&path, &budget()).unwrap();
    let ids: Vec<&str> = detected
        .interpretations
        .iter()
        .map(|found| found.id.as_str())
        .collect();
    assert_eq!(ids, ["pe@0", "installshield-setup@1024"]);
    let default = &detected.interpretations[detected.default.unwrap()];
    assert_eq!(default.id, "installshield-setup@1024");
    for (chosen, format) in [
        (None, "installshield-setup"),
        (Some("installshield-setup@1024"), "installshield-setup"),
        (Some("pe@0"), "pe"),
    ] {
        let doc = open(&path, &budget(), chosen).unwrap();
        assert_eq!(doc.capabilities.format.id, format);
    }
}

/// The volumes of a set are found beside it in the program. InstallShield's
/// own archives are read where they are; an MSI is read from a private copy.
#[test]
fn archives_inside_an_installshield_setup_open_in_place() {
    let folder = Folder::new();
    let [header, first, second] =
        ["data1.hdr", "data1.cab", "data2.cab"].map(|name| fixture(&format!("v7/{name}")));
    let old = fixture("medium.Z");
    let package = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/compound/embedded.msi"),
    )
    .unwrap();
    let path = folder.write(
        "setup.exe",
        &setup(&[
            ("Disk1\\data1.cab", &first),
            ("Disk1\\data1.hdr", &header),
            ("Disk1\\data2.cab", &second),
            ("Disk1\\_setup.lib", &old),
            ("Disk1\\package.msi", &package),
        ]),
    );
    for (name, format) in [
        ("Disk1/data1.hdr", "installshield-cab"),
        ("Disk1/data2.cab", "installshield-cab"),
        ("Disk1/_setup.lib", "installshield-z"),
        ("Disk1/package.msi", "msi"),
    ] {
        let traversal = budget();
        let parent = open(&path, &traversal, None).unwrap();
        let doc = nested(&parent, entry(&parent, name), &traversal, None).unwrap();
        assert_eq!(doc.capabilities.format.id, format, "{name}");
        assert!(doc.warnings.is_empty(), "{name}: {:?}", doc.warnings);
        let copied = traversal.usage().peak_temp_bytes;
        assert!(copied == 0 || format == "msi", "{name}: {copied}");
        for id in 0..doc.entries.len() as u64 {
            read_entry(&doc, id).unwrap();
        }
    }
}

/// A coded or packed file is decoded to a private copy first.
#[test]
fn a_cabinet_inside_an_installshield_setup_inside_a_zip_opens() {
    let folder = Folder::new();
    let program = fixture("setup/PackageForTheWeb.exe");
    let path = folder.write("outer.zip", &zip(&[("apache.exe", &program)]));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let setup = nested(&parent, entry(&parent, "apache.exe"), &traversal, None).unwrap();
    assert_eq!(setup.capabilities.format.id, "installshield-setup");
    let cabinet = nested(&setup, entry(&setup, "package.cab"), &traversal, None).unwrap();
    assert_eq!(cabinet.capabilities.format.id, "cab");
    let read = read_entry(&cabinet, entry(&cabinet, "lines.txt")).unwrap();
    assert_eq!(read.len(), 5050);
}

/// What follows a program is only looked for in a file of its own, so a
/// program inside a setup is copied and not read in place.
#[test]
fn a_setup_inside_an_installshield_setup_opens_as_its_files() {
    let folder = Folder::new();
    let other = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/nsis/solid-lzma.bin"),
    )
    .unwrap();
    let inner = setup(&[("a.txt", b"text")]);
    let path = folder.write(
        "setup.exe",
        &setup(&[("Disk1\\nsis.exe", &other), ("Disk1\\setup.exe", &inner)]),
    );
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    for (name, format) in [
        ("Disk1/nsis.exe", "nsis"),
        ("Disk1/setup.exe", "installshield-setup"),
    ] {
        let doc = nested(&parent, entry(&parent, name), &traversal, None).unwrap();
        assert_eq!(doc.capabilities.format.id, format, "{name}");
    }
}
