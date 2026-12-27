//! Partition tables of the usual tools, and the other tables of hybrid ISO
//! images. `tables.json` has what sfdisk and xorriso say about them
//! (`research/disk-fixtures/tables.py`).
use super::filesystems::image;
use super::*;

macro_rules! files {
    ($($name:literal),+ $(,)?) => {
        &[$(($name, include_bytes!(concat!(
            "../../../../../../tests/fixtures/disk/tables/", $name, ".gz"
        )))),+]
    };
}

const FILES: &[(&str, &[u8])] = files![
    "sfdisk-16.img",
    "sfdisk-1024.img",
    "sgdisk.img",
    "sgdisk-hybrid.img",
    "parted.img",
    "isohybrid.iso",
    "appended.iso",
    "apple.iso",
    "grub.iso",
];
const RECORD: &str = include_str!("../../../../../../tests/fixtures/disk/tables/tables.json");

fn file(name: &str) -> Vec<u8> {
    image(FILES.iter().find(|(known, _)| *known == name).unwrap().1)
}

fn record() -> serde_json::Value {
    serde_json::from_str(RECORD).unwrap()
}

fn fact(doc: &ArchiveSnapshot, id: Option<EntryId>, label: &str) -> String {
    let details = doc.session.metadata_properties(id).format_details;
    let found = details.into_iter().find(|fact| fact.label == label);
    found.map_or_else(String::new, |fact| fact.value)
}

fn views(path: &Path) -> Vec<String> {
    let found = detect_file(path, &budget()).unwrap().interpretations;
    found.into_iter().map(|view| view.format).collect()
}

/// Compare the listed partitions with the record.
fn check(name: &str, doc: &ArchiveSnapshot, data: &[u8]) {
    let record = record();
    let rows = record[name]["partitions"].as_array().unwrap();
    assert_eq!(doc.entries.len(), rows.len(), "{name}");
    for (row, wanted) in doc.entries.iter().zip(rows) {
        let number = |key: &str| wanted[key].as_u64().unwrap();
        let (at, size) = (number("at"), number("size"));
        assert_eq!(
            fact(doc, Some(row.id), "Partition"),
            number("number").to_string()
        );
        assert_eq!(
            fact(doc, Some(row.id), "Byte offset"),
            at.to_string(),
            "{name}"
        );
        assert_eq!(
            fact(doc, Some(row.id), "Label"),
            wanted["name"].as_str().unwrap()
        );
        assert_eq!(row.size, size, "{name}");
        let bytes = read_entry(doc, row.id).unwrap();
        assert!(bytes == data[at as usize..(at + size) as usize], "{name}");
    }
}

#[test]
fn tables_of_the_usual_tools_have_the_partitions_that_sfdisk_lists() {
    for name in [
        "sfdisk-16.img",
        "sfdisk-1024.img",
        "sgdisk.img",
        "sgdisk-hybrid.img",
        "parted.img",
    ] {
        let folder = Folder::new();
        let data = file(name);
        let path = folder.write(name, &data);
        let doc = open(&path, &budget(), None).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(doc.capabilities().format.id, "gpt");
        assert!(doc.warnings.is_empty(), "{name}: {:?}", doc.warnings);
        check(name, &doc, &data);
        let hybrid = name == "sgdisk-hybrid.img";
        assert_eq!(views(&path).contains(&"mbr".to_owned()), hybrid, "{name}");
        if hybrid {
            let table = open(&path, &budget(), Some("mbr")).unwrap();
            assert_eq!(table.entries.len(), 1);
            assert_eq!(read_entry(&table, 0).unwrap(), &data[1 << 20..2 << 20]);
        }
    }
}

#[test]
fn a_disk_that_changed_its_size_keeps_its_partitions() {
    let folder = Folder::new();
    let plain = file("sgdisk.img");
    let opened = |data: &[u8]| open(&folder.write("disk.img", data), &budget(), None).unwrap();
    // The size in the protective MBR does not matter.
    let mut data = plain.clone();
    data[458..462].fill(0xff);
    let doc = opened(&data);
    assert!(doc.warnings.is_empty());
    check("sgdisk.img", &doc, &data);
    // Larger: the backup is where it was.
    data.resize(6 << 20, 0);
    let doc = opened(&data);
    assert!(
        doc.warnings[0].contains("made larger"),
        "{:?}",
        doc.warnings
    );
    check("sgdisk.img", &doc, &data);
    // The backup is lost, or cut off with nothing that a partition has.
    let mut data = plain.clone();
    let end = data.len();
    data[end - 512..].fill(0);
    let doc = opened(&data);
    assert!(
        doc.warnings[0].contains("it is missing"),
        "{:?}",
        doc.warnings
    );
    check("sgdisk.img", &doc, &data);
    let doc = opened(&plain[..end - 16384]);
    assert!(doc.warnings[0].contains("ends before the backup"));
    check("sgdisk.img", &doc, &plain);
    // The first header is lost, or its table is.
    for (at, len) in [(512, 512), (1024, 16384)] {
        let mut data = plain.clone();
        data[at..at + len].fill(0);
        let doc = opened(&data);
        assert!(
            doc.warnings[0].contains("the backup at the end"),
            "{:?}",
            doc.warnings
        );
        check("sgdisk.img", &doc, &data);
        data[end - 512..].fill(0);
        let error = open(&folder.write("disk.img", &data), &budget(), None);
        assert!(matches!(error, Err(ArchiveError::InvalidArchive(_))));
    }
}

#[test]
fn a_cut_disk_lists_what_is_left_of_it() {
    let folder = Folder::new();
    let data = file("sgdisk.img");
    let doc = open(&folder.write("disk.img", &data[..3 << 20]), &budget(), None).unwrap();
    assert_eq!(read_entry(&doc, 0).unwrap(), &data[1 << 20..2 << 20]);
    assert!(matches!(
        read_entry(&doc, 1),
        Err(ArchiveError::InvalidArchive(text)) if text.contains("ends before")
    ));
    assert!(doc.session.damage().is_some());
}

/// Write the checksums of the entries and of the header in sector 1.
fn seal(data: &mut [u8]) {
    let word =
        |data: &[u8], at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
    let (start, count, width) = (word(data, 584) * 512, word(data, 592), word(data, 596));
    let entries = crc32fast::hash(&data[start..start + count * width]);
    data[600..604].copy_from_slice(&entries.to_le_bytes());
    data[528..532].fill(0);
    let header = crc32fast::hash(&data[512..604]);
    data[528..532].copy_from_slice(&header.to_le_bytes());
}

#[test]
fn the_first_header_leads_to_a_backup_inside_a_larger_image() {
    let folder = Folder::new();
    let mut data = file("sgdisk.img");
    data[1024] ^= 1;
    data.resize(6 << 20, 0);
    let doc = open(&folder.write("disk.img", &data), &budget(), None).unwrap();
    assert!(
        doc.warnings[0].contains("the backup that it names"),
        "{:?}",
        doc.warnings
    );
    data[1024] ^= 1;
    check("sgdisk.img", &doc, &data);
}

#[test]
fn an_entry_that_ends_before_it_starts_is_the_only_one_that_is_not_read() {
    let folder = Folder::new();
    let mut data = file("sgdisk.img");
    // The last sector of the second partition, in the third entry.
    let last = 1024 + 2 * 128 + 40;
    data[last..last + 8].copy_from_slice(&100_u64.to_le_bytes());
    seal(&mut data);
    let doc = open(&folder.write("disk.img", &data), &budget(), None).unwrap();
    assert_eq!(doc.entries.len(), 2);
    assert_eq!(read_entry(&doc, 0).unwrap(), &data[1 << 20..2 << 20]);
    assert!(matches!(
        read_entry(&doc, 1),
        Err(ArchiveError::InvalidArchive(text)) if text.contains("before it starts")
    ));
    assert!(doc.session.damage().unwrap().contains("1 partition"));
}

fn extracted(doc: &ArchiveSnapshot, to: &Path) -> crate::archive::ExtractionReport {
    use crate::archive::{ExtractionLimits, ExtractionSelection, extract_archive};
    extract_archive(
        doc,
        &ExtractionSelection::All,
        to,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

#[test]
fn an_extraction_says_that_the_backup_of_the_table_was_read() {
    let folder = Folder::new();
    let mut data = file("sgdisk.img");
    data[512..1024].fill(0);
    let doc = open(&folder.write("disk.img", &data), &budget(), None).unwrap();
    let report = extracted(&doc, &folder.0.join("out"));
    let named = |text: &String| text.contains("read the backup");
    assert_eq!(report.warnings.iter().filter(|text| named(text)).count(), 1);
}

#[test]
fn what_is_cut_off_a_hybrid_image_is_not_read() {
    let folder = Folder::new();
    let data = file("isohybrid.iso");
    // The EFI image goes from 69,632 to 135,168.
    let path = folder.write("disc.iso", &data[..100 << 10]);
    for (view, number, size) in [("mbr", 1, 65536), ("el-torito", 1, 65536)] {
        let doc = open(&path, &budget(), Some(view)).unwrap();
        let row = &doc.entries[number];
        assert!(row.warnings[0].contains("ends before"), "{view}: {row:?}");
        assert_eq!(row.container.size, Some(size), "{view}");
        assert!(matches!(
            read_entry(&doc, row.id),
            Err(ArchiveError::InvalidArchive(_))
        ));
        assert!(doc.session.damage().is_some(), "{view}");
    }
    // A partition wholly behind the end stays in the list.
    let path = folder.write("disc.iso", &data[..64 << 10]);
    let doc = open(&path, &budget(), Some("mbr")).unwrap();
    assert_eq!(doc.entries.len(), 2);
    assert!(!doc.entries[1].warnings.is_empty());
}

/// A partition for the whole disc ends with a cylinder. A program that copies
/// only the disc leaves out what fills it up.
#[test]
fn the_padding_of_a_hybrid_image_can_be_missing() {
    let folder = Folder::new();
    let mut data = file("isohybrid.iso");
    data[458..462].copy_from_slice(&3000_u32.to_le_bytes());
    let path = folder.write("disc.iso", &data);
    let doc = open(&path, &budget(), Some("mbr")).unwrap();
    assert!(
        doc.warnings[0].contains("487424 bytes"),
        "{:?}",
        doc.warnings
    );
    assert!(doc.session.damage().is_none());
    assert!(read_entry(&doc, 0).unwrap() == data);
    // The disc itself says that it has more.
    data[32768 + 80..][..4].copy_from_slice(&600_u32.to_le_bytes());
    let path = folder.write("disc.iso", &data);
    let doc = open(&path, &budget(), Some("mbr")).unwrap();
    assert!(doc.session.damage().is_some());
}

#[test]
fn a_boot_image_in_no_file_has_the_size_of_its_fat_volume() {
    let folder = Folder::new();
    let mut data = file("appended.iso");
    // Without the tables nothing else names the image.
    let end = data.len();
    data[446..510].fill(0);
    data[512..1024].fill(0);
    data[end - 512..].fill(0);
    let path = folder.write("disc.iso", &data);
    let doc = open(&path, &budget(), Some("el-torito")).unwrap();
    assert_eq!(doc.entries[0].size, 65536);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert!(read_entry(&doc, 0).unwrap() == data[145_408..145_408 + 65536]);
    // Nothing says how long it is.
    let at = 145_408 + 510;
    data[at..at + 2].fill(0);
    // The catalog has the size that a computer loads.
    let path = folder.write("disc.iso", &data);
    let doc = open(&path, &budget(), Some("el-torito")).unwrap();
    let report = extracted(&doc, &folder.0.join("out"));
    assert!(
        report.warnings.iter().any(|text| text.contains("how long")),
        "{:?}",
        report.warnings
    );
}

#[test]
fn a_hybrid_iso_image_offers_its_tables_and_boot_images() {
    let record = record();
    for (name, tables) in [
        ("isohybrid.iso", &["gpt", "mbr"][..]),
        ("appended.iso", &["gpt"]),
        ("grub.iso", &["gpt"]),
        ("apple.iso", &["apm"]),
    ] {
        let folder = Folder::new();
        let data = file(name);
        let path = folder.write(name, &data);
        let doc = open(&path, &budget(), None).unwrap();
        assert_eq!(doc.capabilities().format.id, "iso9660", "{name}");
        let mut wanted: Vec<_> = tables.iter().map(ToString::to_string).collect();
        wanted.extend(["el-torito".to_owned(), "raw-disk".to_owned()]);
        let mut found = views(&path);
        found.retain(|format| format != "iso9660");
        found.sort();
        wanted.sort();
        assert_eq!(found, wanted, "{name}");
        for table in tables {
            let doc = open(&path, &budget(), Some(table)).unwrap();
            assert_eq!(doc.capabilities().format.id, *table);
            // The disc and its EFI image are partitions of one table.
            let shared = (name, *table) == ("isohybrid.iso", "gpt");
            assert_eq!(doc.warnings.len(), usize::from(shared), "{name}");
            assert!(
                doc.warnings
                    .iter()
                    .all(|text| text.contains("That is usual"))
            );
            // sfdisk takes the MBR where there is no entry for a GPT.
            if *table == "mbr" || record[name]["table"] == *table {
                check(name, &doc, &data);
            }
        }
        let boot = open(&path, &budget(), Some("el-torito")).unwrap();
        let rows = record[name]["boot"].as_array().unwrap();
        assert_eq!(boot.entries.len(), rows.len(), "{name}");
        for (row, wanted) in boot.entries.iter().zip(rows) {
            let number = |key: &str| wanted[key].as_u64().unwrap();
            let platform = wanted["platform"].as_str().unwrap();
            assert_eq!(
                row.name.display,
                format!("Boot image {} - {platform}.img", number("number"))
            );
            let id = Some(row.id);
            assert_eq!(fact(&boot, id, "Byte offset"), number("at").to_string());
            assert_eq!(
                fact(&boot, id, "Loaded bytes"),
                number("loaded").to_string()
            );
            // The loader of a BIOS reads only the first part of the file.
            let size = if platform == "BIOS" {
                6000
            } else {
                number("loaded")
            };
            assert_eq!(row.size, size, "{name}");
            if platform == "EFI" {
                let volume = nested(&boot, row.id, &budget(), Some(0)).unwrap();
                assert_eq!(
                    read_entry(&volume, entry(&volume, "START.TXT")).unwrap(),
                    b"Start here.\n"
                );
            }
        }
    }
    let folder = Folder::new();
    let path = folder.write("isohybrid.iso", &file("isohybrid.iso"));
    let boot = open(&path, &budget(), Some("el-torito")).unwrap();
    assert_eq!(fact(&boot, Some(0), "File"), "boot/start.bin");
}

#[test]
fn the_efi_partition_of_a_hybrid_image_opens() {
    let folder = Folder::new();
    for (name, table, id) in [
        ("isohybrid.iso", "gpt", 1),
        ("isohybrid.iso", "mbr", 1),
        ("appended.iso", "gpt", 1),
        ("grub.iso", "gpt", 1),
    ] {
        let path = folder.write(name, &file(name));
        let doc = open(&path, &budget(), Some(table)).unwrap();
        let volume = nested(&doc, id, &budget(), Some(0)).unwrap();
        let note = entry(&volume, "START.TXT");
        assert_eq!(read_entry(&volume, note).unwrap(), b"Start here.\n");
    }
    let path = folder.write("apple.iso", &file("apple.iso"));
    let doc = open(&path, &budget(), Some("apm")).unwrap();
    let volume = nested(
        &doc,
        entry(&doc, "Partition 3 - HFSPLUS_Hybrid.img"),
        &budget(),
        Some(0),
    );
    let volume = volume.unwrap();
    assert_eq!(
        read_entry(&volume, entry(&volume, "Guide.txt")).unwrap(),
        b"Read the field notes.\n"
    );
}

#[test]
fn cut_and_changed_tables_end_in_an_error_or_in_partitions() {
    let folder = Folder::new();
    for name in ["sgdisk-hybrid.img", "isohybrid.iso", "apple.iso"] {
        let data = file(name);
        let attempt = |data: &[u8]| {
            let path = folder.write(name, data);
            for view in [
                None,
                Some("gpt"),
                Some("mbr"),
                Some("apm"),
                Some("el-torito"),
            ] {
                if let Ok(doc) = open(&path, &budget(), view) {
                    let _ = read_entry(&doc, 0);
                }
            }
        };
        for part in 1..12 {
            attempt(&data[..data.len() * part / 12]);
        }
        let used: Vec<usize> = (0..data.len().min(140_000))
            .filter(|at| data[*at] != 0)
            .collect();
        let mut changed = data.clone();
        for at in used.iter().step_by((used.len() / 60).max(1)) {
            for value in [data[*at] ^ 0x80, 0xff] {
                changed[*at] = value;
                attempt(&changed);
            }
            changed[*at] = data[*at];
        }
    }
}

/// `hdiutil makehybrid` puts a zero byte behind an entry of an odd length, and
/// fills the last record of each sector.
#[test]
fn a_hybrid_image_of_macos_opens_as_each_of_its_volumes() {
    let folder = Folder::new();
    let packed =
        include_bytes!("../../../../../../tests/fixtures/disk/optical-hdiutil-hybrid.iso.gz");
    let path = folder.write("station.iso", &image(packed));
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "iso9660");
    for n in 0..60 {
        let id = entry(&doc, &format!("Many/file number {n:05}.txt"));
        assert_eq!(
            read_entry(&doc, id).unwrap(),
            format!("file {n}\n").as_bytes()
        );
    }
    let note = entry(&doc, "Docs/Много/élève.txt");
    assert_eq!(read_entry(&doc, note).unwrap(), b"Blue notes.\n");
    let link = doc.entry(entry(&doc, "link")).unwrap();
    assert_eq!(link.kind, crate::archive::EntryKind::Symlink);
    assert_eq!(read_entry(&doc, link.id).unwrap(), b"Guide.txt");
    let map = open(&path, &budget(), Some("apm")).unwrap();
    let volume = nested(&map, map.entries.len() as EntryId - 1, &budget(), None).unwrap();
    assert_eq!(volume.capabilities().format.id, "hfsplus");
    let guide = entry(&volume, "Guide.txt");
    assert_eq!(
        read_entry(&volume, guide).unwrap(),
        b"Read the field notes.\n"
    );
}

/// A file can change between two reads of its first bytes. A size that was checked in
/// one of them is no size for the other: a shift by it ended the program.
#[cfg(unix)]
#[test]
fn a_size_is_checked_again_when_it_is_read_again() {
    use crate::archive::OpenProgressSink;
    use std::os::unix::fs::FileExt as _;
    let qcow = include_bytes!("../../../../../../tests/fixtures/disk/linked/zlib.qcow2.gz");
    let exfat = include_bytes!("../../../../../../tests/fixtures/disk/exfat.img.gz");
    for (name, data, at, changed) in [
        ("zlib.qcow2", image(qcow), 20, &[0, 0, 0, 0][..]),
        ("exfat.img", image(exfat), 108, &[0xff, 0xff]),
    ] {
        let folder = Folder::new();
        let path = folder.write(name, &data);
        open(&path, &budget(), None).unwrap();
        for nth in 0..16 {
            fs::write(&path, &data).unwrap();
            let file = fs::File::options().write(true).open(&path).unwrap();
            // The clock of some file systems has long steps.
            let old = std::time::SystemTime::now() - Duration::from_secs(1000);
            file.set_modified(old).unwrap();
            let reads = Arc::new(AtomicUsize::new(0));
            let (policy, limits) = (FilenamePolicy::default(), ArchiveLimits::default());
            let budget = budget();
            let mut request = OpenRequest::new(&policy, &limits, &budget);
            let counted = Arc::clone(&reads);
            request.progress = OpenProgressSink::every_report(move |_| {
                if counted.fetch_add(1, Ordering::Relaxed) == nth {
                    file.write_all_at(changed, at).unwrap();
                }
            });
            let opened = builtin_registry()
                .open_request(&path, &request)
                .map(|doc| doc.entries.len());
            if reads.load(Ordering::Relaxed) > nth {
                assert_eq!(opened, Err(ArchiveError::SourceChanged), "{name}: {nth}");
            } else {
                assert!(nth > 1, "{name}");
            }
        }
    }
}
