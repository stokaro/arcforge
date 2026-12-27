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
    "twice.qcow",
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
    assert_eq!(record.len(), 17);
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

/// The digest of the disk that the images of `name` have.
fn sum(name: &str) -> String {
    let found = record().into_iter().find(|(known, ..)| known == name);
    found.unwrap_or_else(|| panic!("no {name}")).2
}

/// Open `path` with the files that the user chose for names.
fn with_choices(path: &Path, choices: &[(&str, &Path)]) -> Result<ArchiveSnapshot, ArchiveError> {
    let mut policy = SidecarPolicy::siblings_of(path);
    for (name, file) in choices {
        policy.approve(
            &SidecarReference::Derived((*name).into()),
            file.to_path_buf(),
        );
    }
    let (names, limits, budget) = (
        FilenamePolicy::default(),
        ArchiveLimits::default(),
        budget(),
    );
    let mut request = OpenRequest::new(&names, &limits, &budget);
    request.sidecars = Some(&policy);
    builtin_registry().open_request(path, &request)
}

/// The name and the reason of a file that the user can choose, for an image
/// that does not open without it.
fn asked(found: Result<ArchiveSnapshot, ArchiveError>) -> (String, String) {
    match found {
        Err(ArchiveError::SidecarDenied {
            reference,
            reason,
            selectable: true,
            native,
            ..
        }) => {
            assert_eq!(native.to_string_lossy(), reference);
            (reference, reason)
        }
        other => panic!("{:?}", other.map(|doc| doc.warnings)),
    }
}

fn folders(names: &[&str]) -> Folder {
    let folder = Folder::new();
    for name in names {
        fs::create_dir(folder.0.join(name)).unwrap();
    }
    folder
}

/// The image `middle.qcow2` with another name for its base.
fn overlay(base: &str) -> Vec<u8> {
    let mut image = file("middle.qcow2");
    based_on(&mut image, base);
    image
}

/// An image of version 2 without data of its own: a header, a list of tables
/// that is empty, and the reference counts.
fn empty_overlay(base: &str) -> Vec<u8> {
    const UNIT: usize = 1 << 16;
    let mut image = vec![0; 4 * UNIT];
    image[..8].copy_from_slice(b"QFI\xfb\0\0\0\x02");
    for (at, value) in [(24, 8 << 20), (40, UNIT), (48, 2 * UNIT)] {
        image[at..at + 8].copy_from_slice(&(value as u64).to_be_bytes());
    }
    for (at, value) in [(20, 16), (36, 1), (56, 1)] {
        image[at..at + 4].copy_from_slice(&u32::to_be_bytes(value));
    }
    image[2 * UNIT..][..8].copy_from_slice(&(3 * UNIT as u64).to_be_bytes());
    for n in 0..4 {
        image[3 * UNIT + 2 * n + 1] = 1;
    }
    based_on(&mut image, base);
    image
}

/// The disk `station.raw` with other contents.
fn other_station() -> Vec<u8> {
    let mut data = file("station.raw");
    for byte in &mut data[5 << 20..6 << 20] {
        *byte ^= 0x55;
    }
    data
}

#[test]
fn a_base_beside_the_image_is_not_taken_for_another_one_that_the_image_names() {
    let folder = folders(&["vm", "templates"]);
    let image = folder.write("vm/disk.qcow2", &overlay("../templates/station.raw"));
    folder.write("vm/station.raw", &other_station());
    let right = folder.write("templates/station.raw", &file("station.raw"));
    let (name, reason) = asked(open(&image, &budget(), None));
    assert_eq!(name, "station.raw");
    assert!(reason.contains("../templates/station.raw"), "{reason}");
    let doc = with_choices(&image, &[("station.raw", &right)]).unwrap();
    assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum("middle.qcow2"));
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);

    // The same path to the file beside the image leaves nothing open.
    folder.write("vm/station.raw", &file("station.raw"));
    fs::write(&image, overlay("../vm/station.raw")).unwrap();
    let doc = open(&image, &budget(), None).unwrap();
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum("middle.qcow2"));
}

#[cfg(unix)]
#[test]
fn a_named_path_that_leads_over_a_link_is_not_followed() {
    let folder = folders(&["vm", "store"]);
    let image = folder.write("vm/disk.qcow2", &overlay("../templates/station.raw"));
    folder.write("vm/station.raw", &file("station.raw"));
    folder.write("store/station.raw", &other_station());
    std::os::unix::fs::symlink("store", folder.0.join("templates")).unwrap();
    assert_eq!(asked(open(&image, &budget(), None)).0, "station.raw");
}

#[test]
fn a_file_that_is_used_for_another_path_is_named_everywhere() {
    use crate::archive::{ExtractionLimits, ExtractionSelection, extract_archive};
    let folder = folders(&["vm", "templates"]);
    let right = folder.write("templates/station.raw", &other_station());
    folder.write("vm/station.raw", &file("station.raw"));
    let absolute = right.to_string_lossy().into_owned();
    for (n, stored) in [
        "../gone/station.raw",
        // ArcForge does not look at an absolute path.
        &absolute,
        r"\\server\images\station.raw",
    ]
    .into_iter()
    .enumerate()
    {
        let image = folder.write("vm/disk.qcow2", &empty_overlay(stored));
        let doc = open(&image, &budget(), None).unwrap_or_else(|e| panic!("{stored}: {e}"));
        let named = |warnings: &[String]| {
            warnings
                .iter()
                .filter(|text| text.contains(stored) && text.contains("“station.raw”"))
                .count()
        };
        assert_eq!(named(&doc.warnings), 1, "{stored}: {:?}", doc.warnings);
        let looked = !doc.warnings[0].contains("does not look");
        assert_eq!(looked, n < 1, "{stored}: {:?}", doc.warnings);
        // The files in the disk come from that base, too.
        let table = nested(&doc, 0, &budget(), None).unwrap();
        let volume = nested(&table, 0, &budget(), None).unwrap();
        for (level, doc) in [&doc, &table, &volume].into_iter().enumerate() {
            assert_eq!(named(&doc.warnings), 1, "{stored}: {:?}", doc.warnings);
            let report = extract_archive(
                doc,
                &ExtractionSelection::All,
                &folder.0.join(format!("out-{n}-{level}")),
                &ExtractionLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap();
            assert_eq!(
                named(&report.warnings),
                1,
                "{stored}: {:?}",
                report.warnings
            );
        }
    }
}

#[test]
fn an_image_is_not_its_own_base_when_only_the_names_are_equal() {
    let folder = folders(&["vm", "middle", "templates"]);
    let mut plain = overlay("../templates/disk.qcow2");
    without_format(&mut plain);
    let image = folder.write("vm/disk.qcow2", &plain);
    let base = folder.write("templates/disk.qcow2", &file("packed.qcow"));
    let (name, reason) = asked(open(&image, &budget(), None));
    assert_eq!(name, "disk.qcow2");
    assert!(reason.contains("../templates/disk.qcow2"), "{reason}");
    let doc = with_choices(&image, &[(&name, &base)]).unwrap();
    assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum("middle.qcow2"));

    // Three images with one name. The plain name stands for the second one,
    // so the third is asked for by its path.
    let mut second = overlay("../templates/disk.qcow2");
    without_format(&mut second);
    let second = folder.write("middle/disk.qcow2", &second);
    let mut first = file("middle.qcow2");
    without_format(&mut first);
    based_on(&mut first, "../middle/disk.qcow2");
    fs::write(&image, &first).unwrap();
    let (name, _) = asked(with_choices(&image, &[("disk.qcow2", &second)]));
    assert_eq!(name, "../templates/disk.qcow2");
    let doc = with_choices(&image, &[("disk.qcow2", &second), (&name, &base)]).unwrap();
    assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum("middle.qcow2"));
}

/// The base of a chosen file is named from the folder of that file.
#[test]
fn a_file_beside_the_image_is_not_the_base_of_a_chosen_one() {
    let folder = folders(&["vm", "templates"]);
    let mut top = overlay("/srv/middle.qcow2");
    without_format(&mut top);
    let image = folder.write("vm/disk.qcow2", &top);
    folder.write("vm/station.raw", &other_station());
    let middle = folder.write("templates/middle.qcow2", &overlay("station.raw"));
    let right = folder.write("templates/station.raw", &file("station.raw"));
    let choice = ("middle.qcow2", middle.as_path());
    assert_eq!(asked(with_choices(&image, &[choice])).0, "station.raw");
    let doc = with_choices(&image, &[choice, ("station.raw", &right)]).unwrap();
    assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum("middle.qcow2"));
}

/// A folder below the image is a part of what was copied. A file that has the
/// right name beside the image is not the one that is missing there.
#[test]
fn a_file_that_is_missing_below_the_image_is_asked_for() {
    let folder = Folder::new();
    let missing = |path: &Path, name: &str| match open(path, &budget(), None) {
        Err(ArchiveError::MissingSidecar { reference, .. }) => assert_eq!(reference, name),
        other => panic!("{name}: {:?}", other.map(|doc| doc.warnings)),
    };
    folder.write("station.raw", &file("station.raw"));
    let image = folder.write("disk.qcow2", &overlay("one/station.raw"));
    missing(&image, "one/station.raw");
    let text = String::from_utf8(file("flat.vmdk")).unwrap();
    folder.write("flat-flat.vmdk", &file("flat-flat.vmdk"));
    let text = text.replace("flat-flat", "sub/flat-flat");
    let image = folder.write("flat.vmdk", text.as_bytes());
    missing(&image, "sub/flat-flat.vmdk");
}

#[test]
fn an_image_in_an_archive_finds_the_file_that_it_names() {
    let image = overlay("../station.raw");
    let (wrong, right) = (other_station(), file("station.raw"));
    let all = [
        ("vm/disk.qcow2", image.as_slice()),
        ("vm/station.raw", &wrong),
        ("station.raw", &right),
    ];
    let folder = Folder::new();
    let opened = |files: &[(&str, &[u8])]| {
        let archive = open(&folder.write("disks.zip", &zip(files)), &budget(), None).unwrap();
        nested(&archive, entry(&archive, "vm/disk.qcow2"), &budget(), None)
    };
    let doc = opened(&all).unwrap();
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum("middle.qcow2"));
    // Only the one beside the image.
    let doc = opened(&[all[0], ("vm/station.raw", &right)]).unwrap();
    assert_eq!(doc.warnings.len(), 1);
    assert!(
        doc.warnings[0].contains("“../station.raw”"),
        "{:?}",
        doc.warnings
    );
    assert!(
        doc.warnings[0].contains("“vm/station.raw”"),
        "{:?}",
        doc.warnings
    );
    // A path out of the archive leads nowhere, and an image is not its base.
    let image = overlay("../../station.raw");
    let doc = opened(&[("vm/disk.qcow2", &image), all[1], all[2]]).unwrap();
    assert!(
        doc.warnings[0].contains("“vm/station.raw”"),
        "{:?}",
        doc.warnings
    );
    for name in ["../vm/disk.qcow2", "/srv/disk.qcow2"] {
        let mut image = overlay(name);
        without_format(&mut image);
        assert!(opened(&[("vm/disk.qcow2", &image)]).is_err(), "{name}");
    }
}

#[test]
fn the_last_member_with_a_name_is_the_file() {
    let image = overlay("station.raw");
    let (first, last) = (other_station(), file("station.raw"));
    let mut tar = Vec::new();
    for (name, data) in [
        ("station.raw", &first),
        ("disk.qcow2", &image),
        ("station.raw", &last),
    ] {
        let member = tar_of(name, data);
        tar.extend(&member[..member.len() - 1024]);
    }
    tar.resize(tar.len() + 1024, 0);
    let folder = Folder::new();
    let archive = open(&folder.write("disks.tar", &tar), &budget(), None).unwrap();
    let doc = nested(&archive, entry(&archive, "disk.qcow2"), &budget(), None).unwrap();
    assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum("middle.qcow2"));
}

#[test]
fn a_path_up_inside_the_folder_of_the_selected_image_leads_there() {
    let folder = folders(&["snapshots"]);
    let mut top = overlay("snapshots/middle.qcow2");
    without_format(&mut top);
    let image = folder.write("disk.qcow2", &top);
    folder.write("snapshots/middle.qcow2", &overlay("../station.raw"));
    folder.write("station.raw", &file("station.raw"));
    let doc = open(&image, &budget(), None).unwrap();
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum("middle.qcow2"));
}

#[test]
fn a_name_with_options_gives_the_part_of_the_file_that_they_say() {
    let folder = Folder::new();
    let mut data = vec![0x11; 1 << 20];
    data.extend(file("station.raw"));
    data.extend([0x22; 4096]);
    folder.write("store.img", &data);
    let packed = file("packed.qcow");
    let mut data = vec![0x33; 512];
    data.extend(&packed);
    folder.write("packed.bin", &data);
    let opened = |name: &str, format: bool| {
        let mut image = file("middle.qcow2");
        if !format {
            without_format(&mut image);
        }
        based_on(&mut image, name);
        open(&folder.write("disk.qcow2", &image), &budget(), None)
    };
    let inside = format!(
        r#"json:{{"driver":"qcow","file":{{"driver":"raw","offset":512,"size":{},"file":{{"driver":"file","filename":"packed.bin"}}}}}}"#,
        packed.len()
    );
    for (name, format) in [
        (
            r#"json:{"driver":"raw","offset":1048576,"size":8388608,"file":{"driver":"file","filename":"store.img"}}"#,
            true,
        ),
        (
            r#"json:{"driver":"raw","offset":"1M","size":"8388608","file.driver":"file","file.filename":"store.img"}"#,
            false,
        ),
        (
            r#"json:{"driver":"raw","size":"8M","read-only":true,"file":{"driver":"raw","offset":1048576,"file":{"driver":"file","filename":"store.img","cache":{"direct":true}}}}"#,
            false,
        ),
        (&inside, false),
    ] {
        let doc = opened(name, format).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(
            digest(&read_entry(&doc, 0).unwrap()),
            sum("middle.qcow2"),
            "{name}"
        );
    }
    let refused = |name: &str| match opened(name, false) {
        Err(ArchiveError::Unsupported(text)) => text,
        other => panic!("{name}: {:?}", other.map(|doc| doc.warnings)),
    };
    for (name, option) in [
        (
            r#"json:{"driver":"qcow2","backing":null,"file":{"filename":"store.img"}}"#,
            "backing",
        ),
        (
            r#"json:{"driver":"qcow2","offset":512,"file":{"filename":"store.img"}}"#,
            "offset",
        ),
        (
            r#"json:{"driver":"raw","file":{"driver":"file","filename":"store.img","offset":512}}"#,
            "file.offset",
        ),
        (
            r#"json:{"driver":"raw","offset":"some","file":{"filename":"store.img"}}"#,
            "offset",
        ),
        (
            r#"json:{"driver":"raw","file":{"driver":"blkdebug","image":{"filename":"store.img"}}}"#,
            "blkdebug",
        ),
        (r#"json:{"driver":"raw","file":"store.img"}"#, "file"),
        ("nbd:localhost:10809", "nbd"),
    ] {
        let text = refused(name);
        assert!(text.contains(&format!("“{option}”")), "{name}: {text}");
    }
    match opened(
        r#"json:{"driver":"raw","offset":1048576,"size":838860800,"file":{"filename":"store.img"}}"#,
        false,
    ) {
        Err(ArchiveError::InvalidArchive(text)) => assert!(text.contains("store.img"), "{text}"),
        other => panic!("{:?}", other.map(|doc| doc.warnings)),
    }
}

#[test]
fn a_base_of_a_format_that_is_not_read_is_named_and_not_taken_as_raw() {
    let mut image = file("middle.qcow2");
    without_format(&mut image);
    based_on(&mut image, "base");
    let folder = Folder::new();
    let path = folder.write("disk.qcow2", &image);
    for (start, format) in [
        (b"QED\0".as_slice(), "QED"),
        (b"WithoutFreeSpace", "Parallels"),
        (b"WithouFreSpacExt", "Parallels"),
        (b"LUKS\xba\xbe", "LUKS"),
        (b"Bochs Virtual HD Image", "Bochs"),
    ] {
        let mut base = file("station.raw");
        base[..start.len()].copy_from_slice(start);
        folder.write("base", &base);
        match open(&path, &budget(), None) {
            Err(ArchiveError::Unsupported(text)) => {
                assert!(text.contains(format) && text.contains("“base”"), "{text}");
            }
            other => panic!("{format}: {:?}", other.map(|doc| doc.warnings)),
        }
    }
    // The image says that the bytes are the disk.
    let mut image = file("middle.qcow2");
    based_on(&mut image, "base");
    assert!(open(&folder.write("disk.qcow2", &image), &budget(), None).is_ok());
}

/// `child.vmdk` with another name for its parent.
fn child_of(name: &str) -> Vec<u8> {
    let mut data = file("child.vmdk");
    let start = data
        .windows(21)
        .position(|text| text == b"# Disk DescriptorFile")
        .unwrap();
    let end = start + data[start..].iter().position(|byte| *byte == 0).unwrap();
    let text = String::from_utf8(data[start..end].to_vec()).unwrap();
    let text = text.replace("\"stream.vmdk\"", &format!("\"{name}\""));
    assert!(text.contains(name));
    data[start..start + text.len()].copy_from_slice(text.as_bytes());
    data[start + text.len()..end.max(start + text.len())].fill(0);
    data
}

#[test]
fn the_parent_of_a_vmware_disk_is_found_by_the_same_rules() {
    let folder = folders(&["vm", "templates"]);
    let image = folder.write("vm/disk.vmdk", &child_of("../templates/stream.vmdk"));
    folder.write("vm/stream.vmdk", &file("stream.vmdk"));
    let doc = open(&image, &budget(), None).unwrap();
    assert!(doc.warnings[0].contains("../templates/stream.vmdk"));
    assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum("child.vmdk"));
    let right = folder.write("templates/stream.vmdk", &file("stream.vmdk"));
    assert_eq!(asked(open(&image, &budget(), None)).0, "stream.vmdk");
    assert!(with_choices(&image, &[("stream.vmdk", &right)]).is_ok());

    // The parent has the name of the disk.
    let image = folder.write("vm/disk.vmdk", &child_of(r"..\templates\disk.vmdk"));
    let base = folder.write("templates/disk.vmdk", &file("stream.vmdk"));
    assert_eq!(asked(open(&image, &budget(), None)).0, "disk.vmdk");
    let doc = with_choices(&image, &[("disk.vmdk", &base)]).unwrap();
    assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum("child.vmdk"));

    // A disk with the name of the parent and another identifier.
    let image = folder.write("vm/disk.vmdk", &child_of("/vmfs/volumes/stream.vmdk"));
    folder.write("vm/stream.vmdk", &file("appliance.vmdk"));
    let (name, reason) = asked(open(&image, &budget(), None));
    assert_eq!(name, "stream.vmdk");
    assert!(reason.contains("identifier"), "{reason}");
    // A file that is no VMware disk.
    let image = folder.write("vm/disk.vmdk", &child_of("stream.vmdk"));
    folder.write("vm/stream.vmdk", &file("zlib.qcow2"));
    match open(&image, &budget(), None) {
        Err(ArchiveError::Unsupported(text)) => assert!(text.contains("QCOW2"), "{text}"),
        other => panic!("{:?}", other.map(|doc| doc.warnings)),
    }
}

/// VMware rounds the size in the header up to whole grains. The descriptor
/// has the size of the disk.
#[test]
fn the_descriptor_gives_the_size_of_a_disk_that_ends_inside_a_grain() {
    let whole = file("station.raw");
    let size = 16_300 * 512;
    let folder = Folder::new();
    let mut stream = file("stream.vmdk");
    let at = stream.windows(8).position(|w| w == b"RW 16384").unwrap();
    stream[at..at + 8].copy_from_slice(b"RW 16300");
    let doc = open(&folder.write("stream.vmdk", &stream), &budget(), None).unwrap();
    assert!(read_entry(&doc, 0).unwrap() == whole[..size]);
    // A sparse extent, and one behind it.
    let folder = some(&["split-s001.vmdk", "split-f002.vmdk"]);
    let text = String::from_utf8(file("split.vmdk")).unwrap();
    let text = text.replace("RW 8192 SPARSE", "RW 8100 SPARSE");
    let doc = open(
        &folder.write("split.vmdk", text.as_bytes()),
        &budget(),
        None,
    )
    .unwrap();
    let disk = read_entry(&doc, 0).unwrap();
    assert_eq!(disk.len(), (8100 + 8192) * 512);
    assert!(disk[..8100 * 512] == whole[..8100 * 512]);
    assert!(disk[8100 * 512..] == whole[8192 * 512..]);
    // A whole grain less is a contradiction, and so is more than the header.
    for (from, to) in [("8100", "8064"), ("8100", "8193")] {
        let text = text.replace(from, to);
        let found = open(
            &folder.write("split.vmdk", text.as_bytes()),
            &budget(),
            None,
        );
        assert!(
            matches!(found, Err(ArchiveError::InvalidArchive(_))),
            "{to}"
        );
    }
}

#[test]
fn what_makes_the_contents_doubtful_is_repeated_at_each_level() {
    use crate::archive::{ExtractionLimits, ExtractionSelection, extract_archive};
    let folder = Folder::new();
    let corrupt = folder.write("corrupt.qcow2", &file("counts.qcow2"));
    let mut stream = file("stream.vmdk");
    stream[72] = 1;
    let unclean = folder.write("unclean.vmdk", &stream);
    for (path, text) in [(&corrupt, "corrupt"), (&unclean, "not closed cleanly")] {
        let doc = open(path, &budget(), None).unwrap();
        let table = nested(&doc, 0, &budget(), None).unwrap();
        let volume = nested(&table, 0, &budget(), None).unwrap();
        for (level, doc) in [&doc, &table, &volume].into_iter().enumerate() {
            let report = extract_archive(
                doc,
                &ExtractionSelection::All,
                &folder.0.join(format!("{text}-{level}")),
                &ExtractionLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap();
            for warnings in [&report.warnings, &doc.warnings] {
                let named: Vec<_> = warnings.iter().filter(|w| w.contains(text)).collect();
                assert_eq!(named.len(), 1, "{level}: {warnings:?}");
                let layer = path.file_name().unwrap().to_string_lossy();
                let prefix = format!("In “{layer}”: ");
                assert_eq!(named[0].starts_with(&prefix), level != 0, "{named:?}");
            }
        }
    }
}

#[test]
fn a_parent_without_its_identifier_is_not_left_out() {
    for (from, to) in [
        ("parentCID=ac71f801", "parentCID=ffffffff"),
        ("parentCID=", "xarentCID="),
    ] {
        let mut data = file("child.vmdk");
        let at = data
            .windows(from.len())
            .position(|text| text == from.as_bytes())
            .unwrap();
        data[at..at + to.len()].copy_from_slice(to.as_bytes());
        let found = error(&data);
        assert!(
            found.starts_with("damaged: ") && found.contains("“stream.vmdk”"),
            "{found}"
        );
    }
}

#[test]
fn a_different_copy_of_the_grain_tables_is_a_warning() {
    let folder = some(&["split.vmdk", "split-f002.vmdk"]);
    let plain = file("split-s001.vmdk");
    let word = |at: usize| u32::from_le_bytes(plain[at..at + 4].try_into().unwrap()) as usize;
    // The second list of tables is in sector 21.
    assert_eq!(word(48), 21);
    let table = word(21 * 512) * 512;
    for (at, value) in [(table, 7_u8), (21 * 512, 0xff), (21 * 512 + 3, 0x7f)] {
        let mut data = plain.clone();
        data[at] ^= value;
        folder.write("split-s001.vmdk", &data);
        let doc = open(&folder.0.join("split.vmdk"), &budget(), None).unwrap();
        assert!(doc.warnings[0].contains("different"), "{:?}", doc.warnings);
        assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum("split.vmdk"));
    }
}

#[test]
fn a_grain_of_another_place_is_damage() {
    let mut data = file("stream.vmdk");
    let word =
        |data: &[u8], at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
    let table = word(&data, word(&data, 56) * 512) * 512;
    let used: Vec<usize> = (0..128)
        .map(|slot| table + 4 * slot)
        .filter(|at| word(&data, *at) != 0)
        .collect();
    let (one, other) = (used[0], used[1]);
    for n in 0..4 {
        data.swap(one + n, other + n);
    }
    let folder = Folder::new();
    let doc = open(&folder.write("disk.vmdk", &data), &budget(), None).unwrap();
    match read_entry(&doc, 0) {
        Err(ArchiveError::InvalidArchive(text)) => {
            assert!(text.contains("another place"), "{text}");
        }
        other => panic!("{:?}", other.map(|data| data.len())),
    }
}

#[test]
fn sizes_and_names_that_qemu_takes_are_taken() {
    let folder = Folder::new();
    let whole = image(
        FILES
            .iter()
            .find(|(name, _)| *name == "station.raw")
            .unwrap()
            .1,
    );
    let opened = |changes: &[(usize, &[u8])]| {
        let mut data = file("zlib.qcow2");
        for (at, value) in changes {
            data[*at..*at + value.len()].copy_from_slice(value);
        }
        open(&folder.write("disk.qcow2", &data), &budget(), None).unwrap()
    };
    // The size ends inside a sector.
    let size = (8_u64 << 20) - 300;
    let doc = opened(&[(24, &size.to_be_bytes())]);
    assert!(read_entry(&doc, 0).unwrap() == whole[..(8 << 20) - 512]);
    assert!(doc.warnings.iter().any(|text| text.contains("a sector")));
    let doc = opened(&[(24, &[0; 8])]);
    assert_eq!(read_entry(&doc, 0).unwrap(), b"");
    // A place for the name of a base, and no name.
    let doc = opened(&[(8, &512_u64.to_be_bytes())]);
    assert!(read_entry(&doc, 0).unwrap() == whole);
}

#[test]
fn a_split_disk_with_a_parent_has_its_extents() {
    let folder = all();
    let text = String::from_utf8(file("split.vmdk")).unwrap();
    let text = text.replace(
        "parentCID=ffffffff",
        "parentCID=ac71f802\nparentFileNameHint=\"flat.vmdk\"",
    );
    // More than one space between the words of an extent.
    let text = text.replace("RW 8192 FLAT", "RW  8192   FLAT ");
    let path = folder.write("split.vmdk", text.as_bytes());
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(fact(&doc, "Based on").as_deref(), Some("flat.vmdk"));
    assert_eq!(doc.session.volume_files().len(), 3);
}

#[test]
fn a_chain_can_have_64_other_images() {
    let mut image = file("middle.qcow2");
    without_format(&mut image);
    let folder = Folder::new();
    for n in 0..64 {
        based_on(&mut image, &format!("{:02}", n + 1));
        folder.write(&format!("{n:02}"), &image);
    }
    folder.write("64", &file("station.raw"));
    let doc = open(&folder.0.join("00"), &budget(), None).unwrap();
    assert_eq!(digest(&read_entry(&doc, 0).unwrap()), sum("middle.qcow2"));
}

/// The map of a disk of 1 TB has 16 million compressed clusters.
#[test]
fn a_compressed_cluster_takes_few_bytes_in_the_map() {
    let folder = some(&["zlib.qcow2"]);
    let doc = open(&folder.0.join("zlib.qcow2"), &budget(), None).unwrap();
    let clusters = (8 << 20) / 4096;
    let cache = 8 << 20;
    let map = doc.session.map_bytes() - cache;
    assert!(map <= clusters * 20, "{map}");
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
