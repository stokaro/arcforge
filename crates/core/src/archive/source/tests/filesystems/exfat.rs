//! exFAT volumes that are damaged in one place, cut short, or written in a way
//! that is rare and allowed.
use super::*;

const NAMES: [&str; 4] = ["Notes.txt", "Blocks.bin", "Cards", "Cards/Card.txt"];
/// The first cluster of the heap is number 2.
const HEAP: usize = 2 << 20;
const TABLE: usize = 1 << 20;

fn cluster(number: usize) -> usize {
    HEAP + (number - 2) * 4096
}

fn names(doc: &ArchiveSnapshot) -> Vec<String> {
    doc.entries.iter().map(|e| e.name.display.clone()).collect()
}

/// The volume with a change, and the files that cannot be read with the reason.
fn changed(change: impl FnOnce(&mut Vec<u8>)) -> (Folder, ArchiveSnapshot, Vec<(String, String)>) {
    let mut data = image(XF);
    change(&mut data);
    let f = Folder::new();
    let doc = open(&f.write("volume", &data), &budget(), None).unwrap();
    let found = doc
        .entries
        .iter()
        .filter(|row| !row.is_directory)
        .filter_map(|row| match read_entry(&doc, row.id) {
            Ok(_) => None,
            Err(ArchiveError::InvalidArchive(reason)) => Some((row.name.display.clone(), reason)),
            Err(error) => panic!("{error}"),
        })
        .collect();
    (f, doc, found)
}

#[test]
fn a_damaged_file_is_marked_and_the_others_are_read() {
    for (what, change, name, reason) in [
        (
            "a record that does not match its checksum",
            (|data: &mut Vec<u8>| data[NOTE + 66] ^= 1) as fn(&mut Vec<u8>),
            "Ootes.txt",
            "checksum of its record",
        ),
        (
            "more valid bytes than the file has",
            |data| xf_change(data, NOTE, |set| set[40] = 18),
            NAMES[0],
            "wrong length",
        ),
        (
            "a chain that leads back",
            |data| data[TABLE + 7 * 4] = 7,
            NAMES[1],
            "clusters",
        ),
        (
            "a chain that ends too early",
            |data| data[TABLE + 7 * 4..][..4].fill(0xff),
            NAMES[1],
            "fewer clusters",
        ),
        (
            "clusters outside the volume",
            |data| xf_change(data, NOTE, |set| set[53] = 0xff),
            NAMES[0],
            "outside the volume",
        ),
    ] {
        let (_f, doc, found) = changed(change);
        assert_eq!(doc.entries.len(), NAMES.len(), "{what}");
        assert_eq!(found.len(), 1, "{what}: {found:?}");
        assert_eq!(found[0].0, name, "{what}");
        assert!(found[0].1.contains(reason), "{what}: {found:?}");
        assert!(doc.session.damage().is_some(), "{what}");
    }
}

#[test]
fn two_files_with_the_same_clusters_are_both_marked() {
    // The notes get the first cluster of the other file.
    let (_f, doc, mut found) = changed(|data| xf_change(data, NOTE, |set| set[52] = 7));
    found.sort();
    assert_eq!(names(&doc), NAMES);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!((&*found[0].0, &*found[1].0), (NAMES[1], NAMES[0]));
    assert!(
        found
            .iter()
            .all(|(_, reason)| reason.contains("another item"))
    );
    // The clusters of the allocation bitmap belong to the volume itself.
    let (_f, _, found) = changed(|data| xf_change(data, NOTE, |set| set[52] = 2));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, NAMES[0]);
}

#[test]
fn a_damaged_folder_does_not_hide_the_others() {
    for (what, change, listed) in [
        (
            "its clusters are the top folder",
            (|data: &mut Vec<u8>| xf_change(data, ROOT + 320, |set| set[52] = 5))
                as fn(&mut Vec<u8>),
            3,
        ),
        (
            "a set of records without its last one",
            |data| data[cluster(8) + 64] = 0x41,
            3,
        ),
        (
            "a set that says how many records it has wrongly",
            |data| data[cluster(8) + 1] = 1,
            3,
        ),
        (
            "a record of an unknown kind",
            |data| {
                data[cluster(8) + 96] = 0x86;
            },
            4,
        ),
        (
            "its own record does not match its checksum",
            |data| data[ROOT + 320 + 8] ^= 1,
            4,
        ),
    ] {
        let (_f, doc, found) = changed(change);
        assert_eq!(doc.entries.len(), listed, "{what}: {:?}", names(&doc));
        assert!(found.is_empty(), "{what}: {found:?}");
        assert!(doc.session.damage().unwrap().contains("“Cards”"), "{what}");
        assert!(
            !doc.entry(entry(&doc, "Cards")).unwrap().warnings.is_empty(),
            "{what}"
        );
    }
}

/// The records of exFAT have checksums, so other data in a folder gives no
/// names, and none of it needs an encoding.
#[test]
fn other_data_in_an_exfat_folder_gives_no_names() {
    let noise = super::fat::noise(512);
    let text = b"A text that was written over the folder. ".repeat(13);
    let mut hidden = noise.clone();
    hidden[0] = 0;
    for other in [&noise, &text[..512].to_vec(), &hidden] {
        let (_f, doc, found) = changed(|data| {
            data[cluster(8)..cluster(8) + 512].copy_from_slice(other);
        });
        assert_eq!(names(&doc), NAMES[..3]);
        assert!(found.is_empty(), "{found:?}");
        assert!(doc.session.damage().unwrap().contains("“Cards”"));
    }
    // Behind a sound set, the set stays.
    let (_f, doc, found) = changed(|data| {
        data[cluster(8) + 96..cluster(8) + 512].copy_from_slice(&noise[..416]);
    });
    assert_eq!(names(&doc), NAMES);
    assert!(found.is_empty(), "{found:?}");
    assert!(doc.session.damage().unwrap().contains("“Cards”"));
}

#[test]
fn records_that_a_reader_can_skip_say_nothing_about_damage() {
    let (_f, doc, found) = changed(|data| {
        // The mark of a volume, and a record of a maker with one that belongs
        // to it.
        let end = ROOT + 416;
        data[end] = 0xa0;
        data[end + 32] = 0xbf;
        data[end + 64] = 0xe0;
        // A folder of zero bytes has no cluster, as Linux can make it.
        let empty = end + 96;
        data.copy_within(ROOT + 320..ROOT + 416, empty);
        xf_change(data, empty, |set| {
            set[40..64].fill(0);
            set[66] = b'D';
        });
    });
    assert!(found.is_empty());
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert!(doc.session.damage().is_none());
    assert_eq!(
        names(&doc)[..4],
        ["Notes.txt", "Blocks.bin", "Cards", "Dards"]
    );
}

#[test]
fn a_file_in_clusters_that_the_volume_calls_free_has_a_warning() {
    let (_f, doc, found) = changed(|data| data[HEAP] ^= 16);
    assert!(found.is_empty());
    let row = doc.entry(entry(&doc, NAMES[0])).unwrap();
    assert!(row.warnings[0].contains("free"), "{:?}", row.warnings);
    assert!(doc.session.damage().unwrap().contains("one item"));
    assert!(doc.session.contents_in_doubt());
}

#[test]
fn a_damaged_boot_region_is_read_from_its_copy() {
    for (at, text, damage) in [
        (100, "ArcForge reads its copy", true),
        (12 * 512 + 100, "ArcForge reads the first one", false),
    ] {
        let (_f, doc, found) = changed(|data| data[at] ^= 1);
        assert!(found.is_empty());
        assert_eq!(names(&doc), NAMES);
        assert_eq!(doc.warnings.len(), 1);
        assert!(doc.warnings[0].contains(text), "{:?}", doc.warnings);
        assert_eq!(doc.session.damage().is_some(), damage);
    }
    // With the wrong place of the top folder in the first region only.
    let (_f, doc, _) = changed(|data| data[96] = 9);
    assert_eq!(names(&doc), NAMES);
}

#[test]
fn a_volume_that_was_not_unmounted_opens_with_a_warning() {
    let (_f, doc, found) = changed(|data| data[106] = 2);
    assert!(found.is_empty());
    assert_eq!(doc.warnings.len(), 1);
    assert!(doc.warnings[0].contains("Not unmounted cleanly"));
}

#[test]
fn a_volume_that_was_cut_lists_its_files_and_marks_the_missing_ones() {
    let whole = image(XF);
    let f = Folder::new();
    for (cut, lost) in [
        (cluster(10) + 5, 1),
        (cluster(9), 2),
        (cluster(7) + 4000, 1),
        (cluster(6), 2),
    ] {
        let doc = open(&f.write("volume", &whole[..cut]), &budget(), None).unwrap();
        let listed = if cut > cluster(8) { 4 } else { 3 };
        assert_eq!(names(&doc), NAMES[..listed], "{cut}");
        let failed = |row: &&crate::archive::ArchiveEntry| {
            let result = read_entry(&doc, row.id);
            matches!(result, Err(ArchiveError::InvalidArchive(text)) if text.contains("image ends"))
        };
        assert_eq!(doc.entries.iter().filter(failed).count(), lost, "{cut}");
        assert!(doc.session.damage().is_some(), "{cut}");
    }
    let doc = open(&f.write("volume", &whole[..cluster(11)]), &budget(), None).unwrap();
    assert!(doc.session.damage().is_none());
    assert!(doc.warnings[0].contains("shorter than its volume"));
    for cut in [512, 24 * 512, TABLE + 4096, cluster(5)] {
        invalid(&whole[..cut], "ends before");
    }
}

/// A record can name far more clusters than the image has bytes. The list and
/// the check of the bitmap take no time for them.
#[test]
fn a_volume_that_says_it_is_enormous_opens() {
    let mut data = image(XF);
    let clusters = 262_142u64;
    for at in [0, 12 * 512] {
        data[at + 72..at + 80].copy_from_slice(&(1u64 << 50).to_le_bytes());
        data[at + 84..at + 88].copy_from_slice(&2048u32.to_le_bytes());
        data[at + 92..at + 96].copy_from_slice(&(clusters as u32).to_le_bytes());
    }
    xf_change(&mut data, NOTE, |set| {
        set[56..64].copy_from_slice(&((clusters - 9) * 4096).to_le_bytes());
        set[52] = 11;
    });
    let f = Folder::new();
    let doc = open(&f.write("volume", &data), &budget(), None).unwrap();
    assert_eq!(names(&doc), NAMES);
    let row = doc.entry(entry(&doc, NAMES[0])).unwrap();
    assert_eq!(row.container.size, Some((clusters - 9) * 4096));
    assert!(doc.session.contents_in_doubt());
}
