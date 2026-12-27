//! FAT volumes that other systems left in a state of their own, and ones that
//! are damaged in one place.
use super::optical::in_encoding;
use super::*;
use crate::archive::NameState;

macro_rules! fat {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../../../../../tests/fixtures/disk/fat-",
            $name,
            ".img.gz"
        ))
    };
}
const SHORT: &[u8] = fat!("short-names");
const BIG: &[u8] = fat!("big-clusters");
const ATARI: &[u8] = fat!("atari");

const NAMES: [&str; 8] = [
    "Папка",
    "ПИСЬМА",
    "РАК.TXT",
    "README.TXT",
    "Папка/Глубже",
    "Папка/Palette.bin",
    "ПИСЬМА/ПРИВЕТ.TXT",
    "Папка/Глубже/Notes.txt",
];

fn names(doc: &ArchiveSnapshot) -> Vec<String> {
    let mut names: Vec<_> = doc.entries.iter().map(|e| e.name.display.clone()).collect();
    names.sort();
    names
}

fn sorted(names: &[&str]) -> Vec<String> {
    let mut names: Vec<_> = names.iter().map(|name| (*name).to_owned()).collect();
    names.sort();
    names
}

fn volume(data: &[u8]) -> (Folder, ArchiveSnapshot) {
    let f = Folder::new();
    let doc = open(&f.write("volume", data), &budget(), None).unwrap();
    (f, doc)
}

/// The entries that cannot be read, with the reason.
fn unread(data: &[u8]) -> (ArchiveSnapshot, Vec<(String, String)>) {
    let f = Folder::new();
    let doc = open(&f.write("volume", data), &budget(), None).unwrap();
    let found = doc
        .entries
        .iter()
        .filter_map(|row| match read_entry(&doc, row.id) {
            Ok(_) => None,
            Err(ArchiveError::InvalidArchive(reason)) => Some((row.name.display.clone(), reason)),
            Err(error) => panic!("{error}"),
        })
        .collect();
    (doc, found)
}

fn fact(doc: &ArchiveSnapshot, label: &str) -> String {
    let facts = doc.session.metadata_properties(None).format_details;
    let found = facts.iter().find(|fact| fact.label == label);
    found.unwrap().value.clone()
}

#[test]
fn volumes_with_large_clusters_or_for_an_atari_open() {
    // mcopy -b wrote both, with cluster 0 in the record of a folder for itself.
    for (name, data, kind, cluster) in [
        ("big clusters", BIG, "FAT32", "65536"),
        ("Atari", ATARI, "FAT12", "1024"),
    ] {
        let f = Folder::new();
        let path = f.write("volume", &image(data));
        let found = detect_file(&path, &budget()).unwrap();
        assert_eq!(found.interpretations[found.default.unwrap()].id, "fat@0");
        let doc = open(&path, &budget(), None).unwrap();
        assert_eq!(fact(&doc, "File system"), kind, "{name}");
        assert_eq!(fact(&doc, "Cluster size"), cluster, "{name}");
        assert_eq!(fact(&doc, "State"), "Clean", "{name}");
        let wanted: Vec<_> = NAMES
            .into_iter()
            .filter(|name| name.starts_with("Папка"))
            .collect();
        assert_eq!(names(&doc), sorted(&wanted), "{name}");
        let palette = read_entry(&doc, entry(&doc, "Папка/Palette.bin")).unwrap();
        assert!(palette == (0..=255).cycle().take(76800).collect::<Vec<u8>>());
        let notes = read_entry(&doc, entry(&doc, "Папка/Глубже/Notes.txt")).unwrap();
        assert_eq!(notes, b"Blue notes.\n", "{name}");
        assert!(doc.warnings.is_empty(), "{name}: {:?}", doc.warnings);
    }
}

#[test]
fn short_names_are_read_in_the_encoding_that_is_chosen() {
    let f = Folder::new();
    let path = f.write("volume", &image(SHORT));
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.entries.len(), NAMES.len());
    // A long name is Unicode. The others are shown in CP437 at first.
    for (name, state) in [
        ("Папка/Глубже/Notes.txt", NameState::Resolved),
        ("README.TXT", NameState::Resolved),
        ("ÉÇè.TXT", NameState::Provisional),
        ("Åêæ£îÇ/ÅÉêéàÆ.TXT", NameState::Provisional),
    ] {
        let found = doc.entries.iter().find(|e| e.name.display == name);
        let found = found.unwrap_or_else(|| panic!("{name}: {:?}", names(&doc)));
        assert_eq!(found.name.state, state, "{name}");
    }
    assert!(
        doc.capabilities()
            .supports(ArchiveCapability::ReinterpretNames)
    );
    let doc = in_encoding(&path, "cp866");
    assert_eq!(names(&doc), sorted(&NAMES));
    for row in doc.entries.iter().filter(|row| !row.is_directory) {
        assert_eq!(row.name.state, NameState::Resolved);
        let data = read_entry(&doc, row.id).unwrap();
        if row.name.display.ends_with(".TXT") {
            assert_eq!(data, row.name.display.as_bytes());
        }
    }
    // Windows keeps in two bits that a name is in small letters.
    let mut data = image(SHORT);
    let at = data
        .windows(11)
        .position(|w| w == b"\x90\x80\x8a     TXT")
        .unwrap();
    for (bits, name) in [(8, "рак.TXT"), (16, "РАК.txt"), (24, "рак.txt")] {
        data[at + 12] = bits;
        let doc = in_encoding(&f.write("volume", &data), "cp866");
        assert!(names(&doc).contains(&name.to_owned()), "{name}");
    }
    // The first byte 0xE5 is the mark of a free record, so 5 stands for it.
    data[at] = 5;
    let doc = in_encoding(&f.write("volume", &data), "cp866");
    assert!(
        names(&doc).contains(&"хак.txt".to_owned()),
        "{:?}",
        names(&doc)
    );
}

#[test]
fn a_volume_that_was_not_unmounted_opens_with_a_warning() {
    let table = |data: &[u8]| usize::from(u16::from_le_bytes([data[14], data[15]])) * 512;
    // In the second entry of the table, a bit that is not set says it.
    for (sample, at, bit, text) in [
        (FAT16, 3, 0x80, "Not unmounted cleanly"),
        (FAT16, 3, 0x40, "had errors"),
        (FAT32, 7, 0x08, "Not unmounted cleanly"),
        (FAT32, 7, 0x04, "had errors"),
    ] {
        let mut data = image(sample);
        let at = table(&data) + at;
        data[at] &= !bit;
        let (_f, doc) = volume(&data);
        verify_fat(&doc);
        assert_eq!(doc.warnings.len(), 2, "{:?}", doc.warnings);
        assert!(doc.warnings[0].contains(text), "{:?}", doc.warnings);
        assert!(fact(&doc, "State").contains(text));
        assert!(doc.session.damage().is_none());
        // The second copy of the table was not changed.
        assert!(doc.warnings[1].contains("copies"), "{:?}", doc.warnings);
    }
    // Linux and Windows also use a byte of the boot sector.
    for (sample, at) in [(FAT12, 37), (FAT16, 37), (FAT32, 65)] {
        let mut data = image(sample);
        data[at] = 1;
        let (_f, doc) = volume(&data);
        verify_fat(&doc);
        assert_eq!(doc.warnings.len(), 1);
        assert!(doc.warnings[0].contains("Not unmounted cleanly"));
    }
}

#[test]
fn fat32_can_use_only_one_copy_of_its_table() {
    let mut data = image(FAT32);
    let reserved = usize::from(u16::from_le_bytes([data[14], data[15]])) * 512;
    let size = u32::from_le_bytes(data[36..40].try_into().unwrap()) as usize * 512;
    data[reserved..reserved + size].fill(0);
    data[40] = 0x81;
    let (_f, doc) = volume(&data);
    verify_fat(&doc);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert_eq!(
        fact(&doc, "Allocation table"),
        "Only number 2 of 2 is in use"
    );
    // A table that does not exist is damage, and the first one is there.
    let mut data = image(FAT32);
    data[40] = 0x85;
    let (_f, doc) = volume(&data);
    verify_fat(&doc);
    assert!(doc.session.damage().unwrap().contains("number 6"));
}

#[test]
fn a_file_with_the_mark_of_a_label_is_listed_with_a_warning() {
    let mut data = image(FAT12);
    let at = data.windows(11).position(|w| w == b"PALETTE BIN").unwrap();
    data[at + 11] |= 8;
    let (_f, doc) = volume(&data);
    verify_fat(&doc);
    let row = doc.entry(entry(&doc, "Documents/Palette.bin")).unwrap();
    assert!(row.warnings[0].contains("label"), "{:?}", row.warnings);
}

#[test]
fn what_is_wrong_with_one_item_of_a_fat_volume_leaves_the_others_alone() {
    const NOTE: &str = "Documents/Field notes.txt";
    const PALETTE: &str = "Documents/Palette.bin";
    let original = image(FAT12);
    let all = names(&volume(&original).1);
    for (what, offset, change, name, reason) in [
        (
            "a chain that ends early",
            17088 + 29,
            20,
            PALETTE,
            "fewer clusters",
        ),
        (
            "a chain without a start",
            17024 + 26,
            0,
            NOTE,
            "chain of clusters is broken",
        ),
        (
            "a chain that leads back",
            512 + 3 + 6,
            2,
            PALETTE,
            "clusters",
        ),
    ] {
        let mut data = original.clone();
        data[offset] = change;
        let (doc, found) = unread(&data);
        assert_eq!(names(&doc), all, "{what}");
        assert_eq!(found.len(), 1, "{what}: {found:?}");
        assert_eq!(found[0].0, name, "{what}");
        assert!(found[0].1.contains(reason), "{what}: {found:?}");
        assert!(doc.session.damage().is_some(), "{what}");
    }

    // A long name that belongs to no file: the short name is there.
    let mut data = original.clone();
    data[16960 + 13] ^= 1;
    let (doc, found) = unread(&data);
    assert!(found.is_empty());
    assert_eq!(doc.entries.len(), all.len());
    assert!(
        names(&doc).iter().any(|name| name.contains('~')),
        "{:?}",
        names(&doc)
    );
    assert!(doc.warnings[0].contains("long name"), "{:?}", doc.warnings);
    assert!(doc.session.damage().is_none());

    // Two files with the same cluster. Which of them has the right data is not
    // known.
    let mut data = original.clone();
    data[17088 + 26..17088 + 32].copy_from_slice(&original[17024 + 26..17024 + 32]);
    let (doc, found) = unread(&data);
    assert_eq!(names(&doc), all);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found
            .iter()
            .all(|(_, reason)| reason.contains("another item"))
    );

    // A folder without clusters, and one that is the folder it is in.
    for cluster in [0u8, 2] {
        let mut data = original.clone();
        let at = data.windows(11).position(|w| w == b"EMPTY      ").unwrap();
        data[at + 26] = cluster;
        let (doc, _) = unread(&data);
        assert_eq!(names(&doc), all, "{cluster}");
        assert!(
            doc.session.damage().unwrap().contains("“Empty”"),
            "{cluster}"
        );
        let row = doc.entry(entry(&doc, "Empty")).unwrap();
        assert!(!row.warnings.is_empty(), "{cluster}");
    }

    // The label, unused attribute bits, the size of a folder and an empty file
    // with a cluster say nothing about the files.
    let mut data = original.clone();
    let folder = data
        .windows(11)
        .position(|w| w == b"DOCUME~1   " || w == b"DOCUMENTS  ");
    let folder = folder.unwrap_or_else(|| data.windows(8).position(|w| w == b"DOCUMENT").unwrap());
    data[folder + 11] |= 0xc0;
    data[folder + 28] = 9;
    let blank = data.windows(11).position(|w| w == b"BLANK   BIN").unwrap();
    data[blank + 26] = 9;
    verify_fat(&volume(&data).1);
}

/// Bytes without any order, the same in each run.
pub(super) fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x2545_f491u32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state.to_le_bytes()[1]
    };
    (0..len).map(|_| next()).collect()
}

/// Extract all of `doc`, as a person does who chose no encoding.
fn extracted(f: &Folder, doc: &ArchiveSnapshot) -> crate::archive::ExtractionReport {
    crate::archive::extract_archive(
        doc,
        &crate::archive::ExtractionSelection::All,
        &f.0.join("out"),
        &crate::archive::ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

/// A FAT volume has no checksums. A folder whose sector has other data would
/// show names that no one gave, and ask for their encoding.
#[test]
fn a_fat_folder_with_other_data_is_marked_and_not_listed() {
    let original = image(FAT12);
    let all = names(&volume(&original).1);
    let at = original
        .windows(11)
        .position(|w| w == b".          ")
        .unwrap();
    let text = b"A text that was written over the folder. ".repeat(13);
    for other in [noise(512), text[..512].to_vec()] {
        let mut data = original.clone();
        data[at..at + 512].copy_from_slice(&other);
        let (f, doc) = volume(&data);
        let listed: Vec<_> = all
            .iter()
            .filter(|name| !name.starts_with("Documents/"))
            .cloned()
            .collect();
        assert_eq!(names(&doc), listed);
        let row = doc.entry(entry(&doc, "Documents")).unwrap();
        assert!(row.warnings[0].contains("does not begin"), "{row:?}");
        assert!(doc.session.damage().unwrap().contains("“Documents”"));
        let report = extracted(&f, &doc);
        assert_eq!(report.status, crate::archive::ExtractionStatus::Completed);
        assert!(f.0.join("out/BLANK.BIN").exists());
    }
}

/// One of the two records at the start of a folder is enough to know it, and
/// without them its other records can be right.
#[test]
fn a_fat_folder_without_the_records_of_folders_is_marked_and_listed() {
    let mut data = image(FAT12);
    let all = names(&volume(&data).1);
    let at = data.windows(11).position(|w| w == b".          ").unwrap();
    data[at] = 0xe5;
    let (_f, doc) = volume(&data);
    assert_eq!(names(&doc), all);
    assert_eq!(doc.session.damage(), None);
    data[at + 32] = 0xe5;
    let (_f, doc) = volume(&data);
    assert_eq!(names(&doc), all);
    let row = doc.entry(entry(&doc, "Documents")).unwrap();
    assert!(row.warnings[0].contains("does not begin"), "{row:?}");
}

/// One flipped bit in a name leaves a record with a good place, size and date.
#[test]
fn a_fat_file_with_an_odd_character_in_its_name_is_listed() {
    let original = image(FAT12);
    let count = volume(&original).1.entries.len();
    let blank = original
        .windows(11)
        .position(|w| w == b"BLANK   BIN")
        .unwrap();
    for odd in [1, 2, 0x7f, b'.', b':', b'"', b'*', b'/'] {
        let mut data = original.clone();
        data[blank + 1] = odd;
        let (f, doc) = volume(&data);
        assert_eq!(doc.entries.len(), count, "{odd:#x}");
        assert_eq!(doc.session.damage(), None, "{odd:#x}");
        let report = extracted(&f, &doc);
        assert_eq!(report.status, crate::archive::ExtractionStatus::Completed);
        // The name on the disk depends on what the system allows.
        let mut written = fs::read_dir(f.0.join("out")).unwrap();
        let is_there = written.any(|file| {
            let name = file.unwrap().file_name();
            name.to_string_lossy().ends_with("ANK.BIN")
        });
        assert!(is_there, "{odd:#x}");
        // With a second odd field the record is no file.
        data[blank + 11] |= 0xc0;
        let (_f, doc) = volume(&data);
        assert_eq!(doc.entries.len(), count - 1, "{odd:#x}");
    }
}

#[test]
fn a_fat_folder_with_a_damaged_sector_keeps_the_names_of_the_others() {
    let mut data = image(FAT12);
    let all = names(&volume(&data).1);
    let root = 19 * 512;
    // Free records up to the end of the first sector, noise, and a file.
    let used = (0..16)
        .find(|record| data[root + record * 32] == 0)
        .unwrap();
    for record in used..32 {
        data[root + record * 32] = 0xe5;
    }
    let blank = data.windows(11).position(|w| w == b"BLANK   BIN").unwrap();
    let mut last = data[blank..blank + 32].to_vec();
    last[..11].copy_from_slice(b"LAST    BIN");
    data[root + 1024..root + 1056].copy_from_slice(&last);
    let other = noise(512);
    data[root + 512..root + 1024].copy_from_slice(&other);
    let used_there = other
        .chunks(32)
        .filter(|record| !matches!(record[0], 0 | 0xe5));
    let count = used_there.count();
    let (f, doc) = volume(&data);
    let mut wanted = all.clone();
    wanted.push("LAST.BIN".into());
    wanted.sort();
    assert_eq!(names(&doc), wanted);
    let damage = doc.session.damage().unwrap();
    assert!(
        damage.contains(&format!("{count} of its records")),
        "{damage}"
    );
    assert!(
        doc.entries
            .iter()
            .all(|row| row.name.state == NameState::Resolved)
    );
    extracted(&f, &doc);

    // One damaged record among good ones leaves the good ones alone.
    let mut data = image(FAT12);
    data[root + used * 32..root + used * 32 + 32].copy_from_slice(&noise(32));
    data[root + used * 32 + 11] &= !8;
    let (_f, doc) = volume(&data);
    assert_eq!(names(&doc), all);
    assert!(doc.session.damage().unwrap().contains("one of its records"));
}

#[test]
fn a_fat_volume_that_was_cut_lists_its_files_and_marks_the_missing_ones() {
    let whole = image(BIG);
    let all = names(&volume(&whole).1);
    // The second cluster of the largest file, and the file after it.
    let palette: Vec<u8> = (0..=255).cycle().take(512).collect();
    let at = whole.windows(512).position(|w| w == palette).unwrap();
    let (doc, found) = unread(&whole[..at + 70000]);
    assert_eq!(names(&doc), all);
    assert_eq!(found[0].0, "Папка/Palette.bin", "{found:?}");
    assert!(
        found
            .iter()
            .all(|(_, reason)| reason.contains("image ends"))
    );
    assert!(doc.session.damage().unwrap().contains("ends before"));
    // Only free space is missing.
    let (doc, found) = unread(&whole[..whole.len() - 1]);
    assert!(found.is_empty());
    assert_eq!(names(&doc), all);
    assert!(doc.session.damage().is_none());
    assert!(doc.warnings[0].contains("shorter than its volume"));
    // A folder can be cut, too, and then names are missing.
    for cut in (1..whole.len() / 65536).map(|n| n * 65536) {
        let f = Folder::new();
        let path = f.write("volume", &whole[..cut]);
        let doc = match open(&path, &budget(), None) {
            Ok(doc) => doc,
            Err(ArchiveError::InvalidArchive(reason)) => {
                assert!(reason.contains("ends before the list"), "{cut}: {reason}");
                continue;
            }
            Err(error) => panic!("{cut}: {error}"),
        };
        let damage = doc.session.damage();
        assert!(doc.entries.len() == all.len() || damage.is_some(), "{cut}");
        assert!(!doc.warnings.is_empty(), "{cut}");
    }
    // No part of the list is there.
    invalid(&image(FAT12)[..8192], "ends before the list");
}

#[test]
fn a_fat_volume_with_an_impossible_layout_is_refused() {
    let mut data = image(FAT12);
    data[13] = 0;
    invalid(&data, "cluster");
    let mut data = image(FAT32);
    data[44..48].copy_from_slice(&0xffff_fffeu32.to_le_bytes());
    invalid(&data, "top folder");
}
