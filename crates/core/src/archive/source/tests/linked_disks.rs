//! Virtual disks with compressed data, and ones whose data is in several
//! files. QEMU read each of them for the record in `linked.json`
//! (`research/disk-fixtures/linked.py`).
use super::filesystems::image;
use super::*;
use sha2::{Digest, Sha256};

macro_rules! files {
    ($($name:literal),+ $(,)?) => {
        &[$(($name, include_bytes!(concat!(
            "../../../../../../tests/fixtures/disk/linked/", $name, ".gz"
        )))),+]
    };
}

const FILES: &[(&str, &[u8])] = files![
    "packed.qcow",
    "zlib.qcow2",
    "zstd.qcow2",
    "wide.qcow2",
    "counts.qcow2",
    "snapshots.qcow2",
    "outside.qcow2",
    "outside.raw",
    "loose.qcow2",
    "loose.data",
    "station.raw",
    "middle.qcow2",
    "top.qcow2",
    "stream.vmdk",
    "appliance.vmdk",
    "station.ova",
    "flat.vmdk",
    "flat-flat.vmdk",
    "split.vmdk",
    "split-s001.vmdk",
    "split-f002.vmdk",
    "child.vmdk",
    "server.vmdk",
    "server-delta.vmdk",
];
const RECORD: &str = include_str!("../../../../../../tests/fixtures/disk/linked/linked.json");

fn file(name: &str) -> Vec<u8> {
    let found = FILES.iter().find(|(known, _)| *known == name);
    image(found.unwrap_or_else(|| panic!("no {name}")).1)
}

fn all() -> Folder {
    let folder = Folder::new();
    for (name, data) in FILES {
        folder.write(name, &image(data));
    }
    folder
}

fn some(names: &[&str]) -> Folder {
    let folder = Folder::new();
    for name in names {
        folder.write(name, &file(name));
    }
    folder
}

fn fact(doc: &ArchiveSnapshot, label: &str) -> Option<String> {
    let details = doc.session.metadata_properties(None).format_details;
    details
        .into_iter()
        .find(|fact| fact.label == label)
        .map(|fact| fact.value)
}

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

/// The names of the images with a record, and what QEMU read from them.
fn record() -> Vec<(String, u64, String)> {
    let record: serde_json::Value = serde_json::from_str(RECORD).unwrap();
    let rows = record.as_object().unwrap().iter();
    rows.map(|(name, disk)| {
        let sum = disk["sha256"].as_str().unwrap().to_owned();
        (name.clone(), disk["size"].as_u64().unwrap(), sum)
    })
    .collect()
}

#[test]
fn every_disk_has_the_bytes_that_qemu_reads() {
    let folder = all();
    let record = record();
    assert_eq!(record.len(), 16);
    for (name, size, sum) in record {
        let doc = open(&folder.0.join(&name), &budget(), None)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(doc.entries.len(), 1, "{name}");
        let disk = read_entry(&doc, 0).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(disk.len() as u64, size, "{name}");
        assert_eq!(digest(&disk), sum, "{name}");
    }
}

#[test]
fn files_of_a_partition_are_read_through_compressed_clusters() {
    let folder = all();
    for name in [
        "packed.qcow",
        "zstd.qcow2",
        "stream.vmdk",
        "split.vmdk",
        "flat.vmdk",
    ] {
        let limits = TraversalLimits {
            max_temp_bytes: 0,
            ..Default::default()
        };
        let budget = TraversalBudget::new(limits, &CancellationToken::new());
        let doc = open(&folder.0.join(name), &budget, None).unwrap();
        let table = nested(&doc, 0, &budget, Some(0)).unwrap();
        let volume = nested(&table, 0, &budget, Some(0)).unwrap();
        let note = entry(&volume, "Documents/Field notes.txt");
        assert_eq!(
            read_entry(&volume, note).unwrap(),
            b"Blue notes.\n",
            "{name}"
        );
    }
}

#[test]
fn info_names_the_snapshots_states_and_other_files() {
    let folder = all();
    let doc = |name: &str| open(&folder.0.join(name), &budget(), None).unwrap();
    let kept = doc("snapshots.qcow2");
    assert_eq!(
        fact(&kept, "Snapshots").as_deref(),
        Some("2 (Before, After the change)")
    );
    assert!(kept.warnings.is_empty(), "{:?}", kept.warnings);
    let counts = doc("counts.qcow2");
    assert!(
        fact(&counts, "State")
            .unwrap()
            .contains("Not closed cleanly")
    );
    assert!(counts.warnings.iter().any(|w| w.contains("corrupt")));
    let top = doc("top.qcow2");
    assert_eq!(
        fact(&top, "Based on").as_deref(),
        Some("middle.qcow2, station.raw")
    );
    assert_eq!(
        fact(&doc("outside.qcow2"), "Data file").as_deref(),
        Some("outside.raw")
    );
    assert_eq!(
        fact(&doc("split.vmdk"), "Extent files").as_deref(),
        Some("2")
    );
    // The files of a split disk are the disk. The base of an overlay is not
    // a part of it.
    let volumes = |doc: &ArchiveSnapshot| doc.session.volume_files().len();
    assert_eq!(volumes(&doc("split.vmdk")), 3);
    assert_eq!(volumes(&top), 1);
}

#[test]
fn a_missing_file_is_named() {
    for (image, missing, kind) in [
        ("top.qcow2", "middle.qcow2", "backing file"),
        ("outside.qcow2", "outside.raw", "data file"),
        ("split.vmdk", "split-s001.vmdk", "image extent"),
        ("child.vmdk", "stream.vmdk", "backing file"),
    ] {
        let folder = some(&[image]);
        match open(&folder.0.join(image), &budget(), None) {
            Err(ArchiveError::MissingSidecar {
                kind: found,
                reference,
                ..
            }) => {
                assert_eq!((found.as_str(), reference.as_str()), (kind, missing));
            }
            other => panic!("{image}: {:?}", other.map(|doc| doc.entries.len())),
        }
    }
    // The second level says what it needs, too.
    let folder = some(&["top.qcow2", "middle.qcow2"]);
    assert!(matches!(
        open(&folder.0.join("top.qcow2"), &budget(), None),
        Err(ArchiveError::MissingSidecar { reference, .. }) if reference == "station.raw"
    ));
}

/// Take the format of the backing file out of the header, so that its content
/// decides.
fn without_format(image: &mut [u8]) {
    let kind = [0xe2, 0x79, 0x2a, 0xca];
    let at = image.windows(4).position(|field| field == kind).unwrap();
    image[at + 3] = 0;
}

/// `name` in the header of a QCOW2 image as the name of its backing file.
fn based_on(image: &mut [u8], name: &str) {
    let at = 60_000;
    image[8..16].copy_from_slice(&(at as u64).to_be_bytes());
    image[16..20].copy_from_slice(&(name.len() as u32).to_be_bytes());
    image[at..at + name.len()].copy_from_slice(name.as_bytes());
}

#[test]
fn names_from_other_computers_lead_only_to_the_folder_of_the_image() {
    let folder = some(&["station.raw"]);
    let outer = folder.0.join("inner");
    fs::create_dir(&outer).unwrap();
    let sum = record()
        .into_iter()
        .find(|(name, ..)| name == "middle.qcow2");
    let sum = sum.unwrap().2;
    let mut middle = file("middle.qcow2");
    for name in ["/var/lib/images/station.raw", "../station.raw"] {
        based_on(&mut middle, name);
        // Beside the image there is none. The one above it stays closed.
        fs::write(outer.join("middle.qcow2"), &middle).unwrap();
        assert!(matches!(
            open(&outer.join("middle.qcow2"), &budget(), None),
            Err(ArchiveError::MissingSidecar { reference, .. }) if reference == "station.raw"
        ));
        let path = folder.write("middle.qcow2", &middle);
        let doc = open(&path, &budget(), None).unwrap();
        assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum);
    }
    // Below the folder of the image, and then beside the image there.
    without_format(&mut middle);
    based_on(&mut middle, "inner/middle.qcow2");
    let top = folder.write("top.qcow2", &middle);
    based_on(&mut middle, "station.raw");
    fs::write(outer.join("middle.qcow2"), &middle).unwrap();
    fs::rename(folder.0.join("station.raw"), outer.join("station.raw")).unwrap();
    let doc = open(&top, &budget(), None).unwrap();
    assert_eq!(
        fact(&doc, "Based on").as_deref(),
        Some("inner/middle.qcow2, inner/station.raw")
    );
}

/// The base has the same disk in each format, so the overlay has the same, too.
#[test]
fn a_disk_can_be_based_on_an_image_of_any_format() {
    let mut middle = file("middle.qcow2");
    without_format(&mut middle);
    based_on(&mut middle, "base");
    let sum = record()
        .into_iter()
        .find(|(name, ..)| name == "middle.qcow2");
    let sum = sum.unwrap().2;
    let folder = Folder::new();
    let path = folder.write("overlay", &middle);
    macro_rules! other {
        ($name:literal) => {
            image(include_bytes!(concat!(
                "../../../../../../tests/fixtures/disk/",
                $name,
                ".img.gz"
            )))
        };
    }
    for (name, base) in [
        ("vdi", other!("vdi-dynamic")),
        ("fixed vdi", other!("vdi-fixed")),
        ("vhd", other!("vhd-dynamic")),
        ("fixed vhd", other!("vhd-fixed")),
        ("vhdx", other!("vhdx-dynamic")),
        ("vmdk", file("appliance.vmdk")),
        ("qcow", file("packed.qcow")),
        ("qcow2", file("zstd.qcow2")),
        ("raw", file("station.raw")),
    ] {
        folder.write("base", &base);
        let doc = open(&path, &budget(), None).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum, "{name}");
    }
}

#[cfg(unix)]
#[test]
fn links_are_not_followed_to_a_file_that_an_image_names() {
    let folder = some(&["middle.qcow2"]);
    let other = some(&["station.raw"]);
    let link = folder.0.join("station.raw");
    std::os::unix::fs::symlink(other.0.join("station.raw"), &link).unwrap();
    let path = folder.0.join("middle.qcow2");
    let denied = open(&path, &budget(), None);
    assert!(matches!(
        denied,
        Err(ArchiveError::SidecarDenied {
            selectable: true,
            ..
        })
    ));
    // The user can choose it.
    let mut choice = SidecarPolicy::siblings_of(&path);
    let name = SidecarReference::Derived("station.raw".into());
    choice.approve(&name, other.0.join("station.raw"));
    let (policy, limits, budget) = (
        FilenamePolicy::default(),
        ArchiveLimits::default(),
        budget(),
    );
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.sidecars = Some(&choice);
    assert!(builtin_registry().open_request(&path, &request).is_ok());
}

#[test]
fn chains_that_lead_back_or_go_on_too_long_are_refused() {
    let mut image = file("middle.qcow2");
    without_format(&mut image);
    let folder = Folder::new();
    for (name, next) in [("a", "b"), ("b", "c"), ("c", "b"), ("self", "self")] {
        based_on(&mut image, next);
        folder.write(name, &image);
    }
    match open(&folder.0.join("a"), &budget(), None) {
        Err(ArchiveError::InvalidArchive(text)) => assert!(text.contains("leads back"), "{text}"),
        other => panic!("{:?}", other.map(|doc| doc.entries.len())),
    }
    assert!(open(&folder.0.join("self"), &budget(), None).is_err());
    for n in 0..70 {
        based_on(&mut image, &format!("{:02}", n + 1));
        folder.write(&format!("{n:02}"), &image);
    }
    match open(&folder.0.join("00"), &budget(), None) {
        Err(ArchiveError::Unsupported(text)) => assert!(text.contains("64"), "{text}"),
        other => panic!("{:?}", other.map(|doc| doc.entries.len())),
    }
}

#[test]
fn an_appliance_opens_its_disk_and_finds_the_parts_of_a_split_one() {
    let folder = some(&["station.ova"]);
    let ova = open(&folder.0.join("station.ova"), &budget(), None).unwrap();
    let disk = nested(&ova, entry(&ova, "station-disk1.vmdk"), &budget(), None).unwrap();
    let sum = |name: &str| record().into_iter().find(|(n, ..)| n == name).unwrap().2;
    assert_eq!(digest(&read_entry(&disk, 0).unwrap()), sum("stream.vmdk"));
    let table = nested(&disk, 0, &budget(), Some(0)).unwrap();
    assert_eq!(table.capabilities().format.id, "mbr");

    // The parts of a disk in the same folder of an archive.
    let names = ["split.vmdk", "split-s001.vmdk", "split-f002.vmdk"];
    let parts: Vec<_> = names.iter().map(|name| (*name, file(name))).collect();
    let stored: Vec<_> = parts
        .iter()
        .map(|(name, data)| (format!("Disks/{name}"), data.as_slice()))
        .collect();
    let stored: Vec<_> = stored
        .iter()
        .map(|(name, data)| (name.as_str(), *data))
        .collect();
    let archive = open(&folder.write("disks.zip", &zip(&stored)), &budget(), None).unwrap();
    let id = entry(&archive, "Disks/split.vmdk");
    let disk = nested(&archive, id, &budget(), None).unwrap();
    assert_eq!(digest(&read_entry(&disk, 0).unwrap()), sum("split.vmdk"));
}

#[test]
fn a_change_of_any_file_of_a_disk_ends_the_document() {
    for (image, part) in [
        ("top.qcow2", "station.raw"),
        ("split.vmdk", "split-f002.vmdk"),
    ] {
        let folder = all();
        let doc = open(&folder.0.join(image), &budget(), None).unwrap();
        replace(&folder.0.join(part), &file(part));
        assert!(matches!(
            read_entry(&doc, 0),
            Err(ArchiveError::SourceChanged)
        ));
    }
}

fn error(image: &[u8]) -> String {
    let folder = Folder::new();
    match open(&folder.write("image", image), &budget(), None) {
        Err(ArchiveError::InvalidArchive(text)) => format!("damaged: {text}"),
        Err(ArchiveError::Unsupported(text)) => format!("unsupported: {text}"),
        Err(other) => panic!("{other:?}"),
        Ok(_) => "opened".into(),
    }
}

#[test]
fn a_feature_that_is_not_read_is_named_and_a_contradiction_is_damage() {
    let changed = |name: &str, changes: &[(usize, &[u8])]| {
        let mut data = file(name);
        for (at, value) in changes {
            data[*at..*at + value.len()].copy_from_slice(value);
        }
        error(&data)
    };
    for (image, changes, wanted) in [
        (
            "zlib.qcow2",
            &[(32, &[0, 0, 0, 2][..])][..],
            "unsupported: This QCOW disk is encrypted with LUKS",
        ),
        (
            "packed.qcow",
            &[(36, &[0, 0, 0, 1])],
            "unsupported: This QCOW disk is encrypted with AES",
        ),
        (
            "zlib.qcow2",
            &[(4, &[0, 0, 0, 4])],
            "unsupported: QCOW version 4 is unknown",
        ),
        (
            "zstd.qcow2",
            &[(104, &[2])],
            "unsupported: QCOW2 compression type 2 is unknown",
        ),
        (
            "zlib.qcow2",
            &[(77, &[1])],
            "unsupported: This QCOW2 image needs a feature that ArcForge does not know: bit 16",
        ),
        ("zlib.qcow2", &[(99, &[7])], "damaged: "),
        (
            "stream.vmdk",
            &[(77, &[2])],
            "unsupported: VMDK compression method 2 is unknown",
        ),
        (
            "stream.vmdk",
            &[(4, &[9])],
            "unsupported: VMDK version 9 is unknown",
        ),
        (
            "split-s001.vmdk",
            &[],
            "unsupported: This file is one part of a split VMware disk",
        ),
    ] {
        let found = changed(image, changes);
        assert!(found.starts_with(wanted), "{image}: {found}");
    }
    // A stream without its end has no list of its grains.
    let stream = file("appliance.vmdk");
    let found = error(&stream[..stream.len() - 1024]);
    assert!(
        found.starts_with("damaged: ") && found.contains("missing"),
        "{found}"
    );
}

#[test]
fn vmdk_descriptors_can_have_other_lines_kinds_and_encodings() {
    let folder = some(&["split-s001.vmdk", "split-f002.vmdk"]);
    let text = String::from_utf8(file("split.vmdk")).unwrap();
    let opened = |text: &[u8]| open(&folder.write("split.vmdk", text), &budget(), None);
    // Zeros without a file, and lines that ArcForge has no use for.
    let more = text.replace(
        "\nRW 8192 FLAT",
        "\nchangeTrackPath=\"x-ctk.vmdk\"\nisNativeSnapshot=\"no\"\nRDONLY 2048 ZERO\nRW 8192 FLAT",
    );
    let more = more.replace('\n', "\r\n");
    let doc = opened(more.as_bytes()).unwrap();
    let disk = read_entry(&doc, 0).unwrap();
    assert_eq!(disk.len(), 9 << 20);
    assert!(disk[4 << 20..5 << 20].iter().all(|byte| *byte == 0));
    assert_eq!(disk[(9 << 20) - 1], 255);
    // A name in the encoding that the descriptor gives.
    let mut data = text
        .replace("version=1", "version=1\nencoding=\"windows-1251\"")
        .into_bytes();
    let at = data.windows(5).position(|w| w == b"split").unwrap();
    data.splice(at..at + 5, [0xc4, 0xe8, 0xf1, 0xea]);
    let first = folder.0.join("split-s001.vmdk");
    fs::rename(&first, folder.0.join("Диск-s001.vmdk")).unwrap();
    assert!(opened(&data).is_ok());
    fs::rename(folder.0.join("Диск-s001.vmdk"), &first).unwrap();
    let refused = |from: &str, to: &str| match opened(text.replace(from, to).as_bytes()) {
        Err(error) => error.to_string(),
        Ok(_) => "opened".into(),
    };
    assert!(refused("FLAT", "SESPARSE").contains("SESPARSE"));
    assert!(refused("twoGbMaxExtentSparse", "fullDevice").contains("physical disk"));
    assert!(refused("8192 FLAT", "8193 FLAT").contains("too short"));
    assert!(refused("ffffffff", "0000zzzz").contains("parent"));
}

#[test]
fn a_parent_that_changed_is_not_joined() {
    let folder = all();
    let mut parent = file("stream.vmdk");
    let at = parent.windows(8).position(|w| w == b"ac71f801").unwrap();
    parent[at + 7] = b'9';
    folder.write("stream.vmdk", &parent);
    let found = open(&folder.0.join("child.vmdk"), &budget(), None);
    assert!(
        matches!(found, Err(ArchiveError::InvalidArchive(text)) if text.contains("was changed"))
    );
}

#[test]
fn counts_that_do_not_match_are_a_warning() {
    let mut data = file("zstd.qcow2");
    let table = u64::from_be_bytes(data[48..56].try_into().unwrap()) as usize;
    let block = u64::from_be_bytes(data[table..table + 8].try_into().unwrap()) as usize;
    data[block..block + 64].fill(0);
    let folder = Folder::new();
    let doc = open(&folder.write("image", &data), &budget(), None).unwrap();
    assert!(doc.warnings.iter().any(|w| w.contains("reference counts")));
    let sum = record().into_iter().find(|(name, ..)| name == "zstd.qcow2");
    assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum.unwrap().2);
}

#[test]
fn cut_and_changed_images_end_in_an_error_or_in_a_disk() {
    let folder = all();
    for name in [
        "packed.qcow",
        "zlib.qcow2",
        "zstd.qcow2",
        "wide.qcow2",
        "snapshots.qcow2",
        "top.qcow2",
        "stream.vmdk",
        "appliance.vmdk",
        "split.vmdk",
        "child.vmdk",
        "server-delta.vmdk",
    ] {
        let data = file(name);
        let selected = if name == "server-delta.vmdk" {
            "server.vmdk"
        } else {
            name
        };
        let attempt = |data: &[u8]| {
            folder.write(name, data);
            if let Ok(doc) = open(&folder.0.join(selected), &budget(), None) {
                let _ = read_entry(&doc, 0);
            }
        };
        for part in 1..16 {
            attempt(&data[..data.len() * part / 16]);
        }
        // Change only bytes that say something.
        let used: Vec<usize> = (0..data.len()).filter(|at| data[*at] != 0).collect();
        let mut changed = data.clone();
        for at in used.iter().step_by((used.len() / 160).max(1)) {
            changed[*at] ^= 0x41;
            attempt(&changed);
            changed[*at] = 0xff;
            attempt(&changed);
            changed[*at] = data[*at];
        }
        folder.write(name, &data);
    }
}
