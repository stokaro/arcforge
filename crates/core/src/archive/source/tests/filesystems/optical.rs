//! Optical images written by xorriso, genisoimage, hdiutil and newfs_udf.
//! research/optical-fixtures/optical.py checked each one with libudfread,
//! bsdtar or the macOS UDF driver before packing it.
use super::*;
use crate::archive::{EntryKind, ExtractionLimits, ExtractionSelection, plan_extraction};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

macro_rules! optical {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../../../../../tests/fixtures/disk/optical-",
            $name,
            ".gz"
        ))
    };
}

const PLAIN: &[u8] = optical!("plain.iso");
const ROCK: &[u8] = optical!("rock-ridge-joliet.iso");
const RELOCATED: &[u8] = optical!("relocated.iso");
const HDIUTIL: &[u8] = optical!("hdiutil-joliet.iso");
const BRIDGE: &[u8] = optical!("bridge-udf102.iso");
const UDF102: &[u8] = optical!("hdiutil-udf102.iso");
const UDF150: &[u8] = optical!("hdiutil-udf150.iso");
const UDF201: &[u8] = optical!("newfs-udf201.img");
const UDF250: &[u8] = optical!("newfs-udf250.img");
const UDF260: &[u8] = optical!("newfs-udf260.img");
const ZISOFS: &[u8] = optical!("zisofs.iso");
const ZISOFS2: &[u8] = optical!("zisofs2.iso");
const BSDTAR: &[u8] = optical!("bsdtar.iso");
const MAKEFS: &[u8] = optical!("makefs.iso");
const MACPC: &[u8] = optical!("mac-pc.iso");
const SESSION: &[u8] = optical!("later-session.iso");
const KOI8: &[u8] = optical!("koi8.iso");
/// The permissions of a tree, as `optical.py modes` made them.
const MODES: &[u8] = optical!("modes.iso");
const MODES_UDF: &[u8] = optical!("modes-hdiutil-udf.iso");
const MODES_DISC: &[u8] = optical!("modes-disc.iso");
const MODES_DISC_UDF: &[u8] = optical!("modes-disc-udf.iso");
/// The test that uses it writes sparse files of more than 4 GiB.
#[cfg(unix)]
const BOTH: &[u8] = optical!("bridge-zisofs.iso");

const SAMPLES: &str = "12422cd2965fc1de1f3c524bffe86e5ae22a83a2dbf616824df6f437569186ee";
const STAMP: i64 = 1_735_689_600;

fn files() -> BTreeMap<String, Vec<u8>> {
    [
        ("README.txt", &b"ArcForge optical input\n"[..]),
        ("Docs/Guide.txt", b"A file one folder down.\n"),
        ("Blank.txt", b""),
        ("Привет.txt", "Не только ASCII.\n".as_bytes()),
        ("A/B/C/D/E/F/G/H/I/deep.txt", b"Nine levels down.\n"),
        ("A rather long file name for Joliet and UDF.txt", b"Long.\n"),
    ]
    .into_iter()
    .map(|(name, bytes)| (name.to_owned(), bytes.to_vec()))
    .collect()
}

fn folders() -> BTreeSet<String> {
    let mut out = BTreeSet::from(["Empty", "Docs", "Data"].map(String::from));
    let mut path = String::new();
    for c in "ABCDEFGHI".chars() {
        if !path.is_empty() {
            path.push('/');
        }
        path.push(c);
        out.insert(path.clone());
    }
    out
}

#[derive(Default)]
struct Tree {
    folders: BTreeSet<String>,
    files: BTreeMap<String, Vec<u8>>,
    links: BTreeMap<String, Vec<u8>>,
}

fn tree(doc: &ArchiveSnapshot) -> Tree {
    let mut out = Tree::default();
    for e in &doc.entries {
        let path = e.name.display.clone();
        match e.kind {
            EntryKind::Directory => {
                out.folders.insert(path);
            }
            EntryKind::Symlink => {
                out.links.insert(path, read_entry(doc, e.id).unwrap());
            }
            _ => {
                out.files.insert(path, read_entry(doc, e.id).unwrap());
            }
        }
    }
    out
}

fn opened(f: &Folder, name: &str, packed: &[u8]) -> ArchiveSnapshot {
    open(&f.write(name, &image(packed)), &budget(), None).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn fact(doc: &ArchiveSnapshot, label: &str) -> Option<String> {
    doc.session
        .metadata_properties(None)
        .format_details
        .iter()
        .find(|d| d.label == label)
        .map(|d| d.value.clone())
}

/// `linked` is false for genisoimage's UDF tree, which records the link
/// as an empty file.
fn check(name: &str, doc: &ArchiveSnapshot, linked: bool) {
    let mut found = tree(doc);
    let samples = found
        .files
        .remove("Data/Samples.bin")
        .unwrap_or_else(|| panic!("{name}: no Data/Samples.bin"));
    assert_eq!(format!("{:x}", Sha256::digest(&samples)), SAMPLES, "{name}");
    assert_eq!(found.folders, folders(), "{name}");
    let mut want = files();
    if linked {
        assert_eq!(
            found.links,
            BTreeMap::from([("Link".to_owned(), b"README.txt".to_vec())]),
            "{name}"
        );
    } else {
        assert!(found.links.is_empty(), "{name}");
        want.insert("Link".into(), Vec::new());
    }
    assert_eq!(found.files, want, "{name}");
    assert!(!doc.capabilities().format.write, "{name}");
}

#[test]
fn iso_9660_trees_from_four_writers_keep_names_links_and_bytes() {
    let f = Folder::new();
    for (name, data, names) in [
        ("xorriso", ROCK, "Rock Ridge"),
        ("genisoimage", RELOCATED, "Rock Ridge"),
        ("hdiutil", HDIUTIL, "Joliet"),
    ] {
        let doc = opened(&f, name, data);
        assert_eq!(doc.capabilities().format.id, "iso9660", "{name}");
        assert_eq!(fact(&doc, "Names").as_deref(), Some(names), "{name}");
        assert!(!fact(&doc, "Volume name").unwrap().contains('\0'), "{name}");
        check(name, &doc, true);
        let readme = doc.entry(entry(&doc, "README.txt")).unwrap();
        assert_eq!(readme.modified_time.utc_seconds, Some(STAMP), "{name}");
        assert_eq!(readme.unix_mode, Some(0o100644), "{name}");
    }
    // The relocation folder held only the moved directory.
    let doc = opened(&f, "deep", RELOCATED);
    assert!(
        doc.entries
            .iter()
            .all(|e| !e.name.display.contains("rr_moved"))
    );
    // Level 1 names without extensions.
    let doc = opened(&f, "plain", PLAIN);
    assert_eq!(fact(&doc, "Names").as_deref(), Some("ISO 9660"));
    assert_eq!(
        read_entry(&doc, entry(&doc, "README.TXT")).unwrap(),
        b"ArcForge optical input\n"
    );
    assert_eq!(
        read_entry(&doc, entry(&doc, "A/B/C/D/E/F/G/H/I/DEEP.TXT")).unwrap(),
        b"Nine levels down.\n"
    );
    assert_eq!(
        doc.entry(entry(&doc, "README.TXT")).unwrap().unix_mode,
        None
    );
}

#[test]
fn udf_revisions_from_three_writers_list_the_same_tree() {
    let f = Folder::new();
    for (name, data, revision) in [
        ("genisoimage bridge", BRIDGE, "UDF 1.02"),
        ("hdiutil 1.02", UDF102, "UDF 1.02"),
        ("hdiutil 1.50", UDF150, "UDF 1.50"),
        ("newfs_udf 2.01", UDF201, "UDF 2.01"),
        ("newfs_udf 2.50", UDF250, "UDF 2.50"),
        ("newfs_udf 2.60", UDF260, "UDF 2.60"),
    ] {
        let path = f.write(name, &image(data));
        let doc = open(&path, &budget(), Some("udf")).unwrap();
        assert_eq!(doc.capabilities().format.id, "udf", "{name}");
        assert_eq!(
            fact(&doc, "File system").as_deref(),
            Some(revision),
            "{name}"
        );
        check(name, &doc, data != BRIDGE);
    }
    let doc = opened(&f, "metadata", UDF250);
    assert_eq!(fact(&doc, "Metadata partition").as_deref(), Some("Yes"));
    let path = f.write("bridge", &image(BRIDGE));
    let doc = open(&path, &budget(), Some("udf")).unwrap();
    let readme = doc.entry(entry(&doc, "README.txt")).unwrap();
    assert_eq!(readme.modified_time.utc_seconds, Some(STAMP));
}

#[test]
fn images_of_other_writers_have_the_same_tree() {
    let f = Folder::new();
    for (name, data) in [
        ("bsdtar", BSDTAR),
        ("makefs", MAKEFS),
        ("a Mac and a PC", MACPC),
        ("a later session", SESSION),
        ("a bridge", BRIDGE),
    ] {
        let doc = opened(&f, name, data);
        assert_eq!(doc.capabilities().format.id, "iso9660", "{name}");
        assert_eq!(fact(&doc, "Names").as_deref(), Some("Rock Ridge"), "{name}");
        check(name, &doc, true);
        assert!(doc.warnings.is_empty(), "{name}: {:?}", doc.warnings);
        assert!(doc.session.damage().is_none(), "{name}");
    }
    let doc = opened(&f, "session", SESSION);
    assert_eq!(
        fact(&doc, "Session").as_deref(),
        Some("Made for sector 1000 of a disc")
    );
    let doc = opened(&f, "moved", MAKEFS);
    assert!(fact(&doc, "Moved folders").unwrap().starts_with("1, "));
}

/// Every tree of a disc with several can be chosen, and Info names them.
#[test]
fn a_disc_with_two_file_systems_offers_the_other_one() {
    let f = Folder::new();
    for (name, data, other, words) in [
        ("macpc", MACPC, "hfs", "HFS for the Mac"),
        ("bridge", BRIDGE, "udf", "UDF"),
    ] {
        let path = f.write(name, &image(data));
        let found = detect_file(&path, &budget()).unwrap();
        assert_eq!(
            found.interpretations[found.default.unwrap()].id,
            "iso9660@0"
        );
        assert!(found.find(other).is_ok(), "{name}");
        let doc = open(&path, &budget(), None).unwrap();
        let note = fact(&doc, "Other file systems").unwrap();
        assert!(note.contains(words), "{note}");
        let doc = open(&path, &budget(), Some(other)).unwrap();
        assert_eq!(doc.capabilities().format.id, other);
        assert_eq!(
            read_entry(&doc, entry(&doc, "Docs/Guide.txt")).unwrap(),
            b"A file one folder down.\n"
        );
        let note = fact(&doc, "Other file systems").unwrap();
        assert!(note.contains("ISO 9660"), "{note}");
    }
    // An HFS volume with the remains of an ISO image opens as HFS.
    let mut data = image(MACPC);
    let root = 32768 + 158;
    data[root..root + 8].copy_from_slice(&[9, 0, 0, 0, 0, 0, 0, 9]);
    let doc = open(&f.write("stick", &data), &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "hfs");
}

/// Give the file with `size` bytes in the UDF tree of a genisoimage disc `all`
/// bytes from the same place on. The image itself stays small.
fn enlarge(data: &mut [u8], size: u64, all: u64) {
    /// The most that one extent has, in whole blocks.
    const EXTENT: u64 = (1 << 30) - 2048;
    let set = |block: &mut [u8], at: usize, value: u32| {
        block[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    let mut found = 0;
    for block in data.as_chunks_mut::<2048>().0 {
        match (u16::from_le_bytes([block[0], block[1]]), &block[56..64]) {
            // The partition with the files.
            (5, _) => set(block, 192, 1 << 22),
            (261, bytes) if *bytes == size.to_le_bytes() => {
                block[56..64].copy_from_slice(&all.to_le_bytes());
                let place = u32::from_le_bytes(block[180..184].try_into().unwrap());
                let count = all.div_ceil(EXTENT) as usize;
                set(block, 172, count as u32 * 8);
                for n in 0..count {
                    let before = n as u64 * EXTENT;
                    set(block, 176 + n * 8, (all - before).min(EXTENT) as u32);
                    set(block, 180 + n * 8, place + (before / 2048) as u32);
                }
                block[10..12].copy_from_slice(&(160 + count as u16 * 8).to_le_bytes());
                found += 1;
            }
            _ => continue,
        }
        retag(block);
    }
    assert_eq!(found, 1);
}

fn iso_record(data: &mut [u8], name: &[u8], place: Option<u32>, size: u32) {
    let both = |value: u32| [value.to_le_bytes(), value.to_be_bytes()].concat();
    let at = record(data, name);
    if let Some(place) = place {
        data[at + 2..at + 10].copy_from_slice(&both(place));
    }
    data[at + 10..at + 18].copy_from_slice(&both(size));
}

/// `genisoimage -allow-limited-size` stores the lower 32 bits of a size that
/// is too large for ISO 9660, and only UDF has the right one.
#[cfg(unix)]
#[test]
fn a_file_that_iso_9660_has_a_part_of_gets_its_data_from_udf() {
    const LOST: u64 = 1 << 32;
    let f = Folder::new();
    let large = |data: &[u8]| {
        let path = f.write("bridge", data);
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(LOST + (2 << 20)).unwrap();
        path
    };
    // A size of exactly 4 GiB is zero in ISO 9660, and then it has no place.
    for lower in [23, 0] {
        let mut data = image(BRIDGE);
        enlarge(&mut data, 23, LOST + lower);
        iso_record(&mut data, b"README.TXT;1", None, lower as u32);
        let path = large(&data);
        for view in [None, Some("iso9660")] {
            let doc = open(&path, &budget(), view).unwrap();
            assert_eq!(doc.capabilities().format.id, "iso9660");
            let id = entry(&doc, "README.txt");
            assert_eq!(doc.entry(id).unwrap().size, LOST + lower);
            let details = doc.session.metadata_properties(Some(id)).format_details;
            assert!(
                details
                    .iter()
                    .any(|d| d.label == "Data" && d.value.contains("From the UDF")),
                "{details:?}"
            );
            let fact = fact(&doc, "Files from UDF").unwrap();
            assert!(fact.starts_with("1, "), "{fact}");
            assert!(doc.session.damage().is_none());
        }
    }
    // Such a file with another name in UDF can be any empty one.
    let mut data = image(BRIDGE);
    enlarge(&mut data, 23, LOST);
    iso_record(&mut data, b"README.TXT;1", None, 0);
    let name = [&b"NM\x0f\x01\0"[..], b"README.txt"].concat();
    let at = data.windows(15).position(|w| w == name).unwrap();
    data[at + 14] = b'c';
    let doc = open(&large(&data), &budget(), None).unwrap();
    let row = doc.entry(entry(&doc, "README.txc")).unwrap();
    assert!(row.warnings[0].contains("is empty"), "{:?}", row.warnings);
    // The files that UDF has without data as well are really empty.
    let empty = doc
        .entries
        .iter()
        .filter(|row| row.size == 0 && row.kind == EntryKind::File);
    assert!(empty.count() > 1);
    let marked = doc.entries.iter().filter(|row| !row.warnings.is_empty());
    assert_eq!(marked.count(), 1);
    // The compressed files of a bridge disc are read as before.
    let doc = opened(&f, "both", BOTH);
    assert_eq!(doc.capabilities().format.id, "iso9660");
    zisofs(&doc);
    assert_eq!(fact(&doc, "Files from UDF"), None);

    // UDF has the stored bytes of a compressed file. Which part is missing is
    // not known, so the file is not read.
    let mut data = image(BOTH);
    enlarge(&mut data, 5106, LOST + 5106);
    let doc = open(&large(&data), &budget(), None).unwrap();
    let id = entry(&doc, "Data/Samples.bin");
    let result = read_entry(&doc, id);
    assert!(
        matches!(&result, Err(ArchiveError::Unsupported(text)) if text.contains("--open-as udf")),
        "{result:?}"
    );
    assert_eq!(doc.entry(id).unwrap().container.size, Some(LOST + 5106));
    assert!(
        doc.warnings[0].contains("only a part"),
        "{:?}",
        doc.warnings
    );
}

/// hdiutil stores the largest size that ISO 9660 can say for a larger file.
#[cfg(unix)]
#[test]
fn a_file_with_the_largest_size_of_iso_9660_is_compared_with_udf() {
    use std::os::unix::fs::FileExt as _;
    let f = Folder::new();
    // The blocks that are not zero, and where each one is.
    let packed = image(optical!("hdiutil-large.sp"));
    let number = |at: usize| u64::from_le_bytes(packed[at..at + 8].try_into().unwrap());
    let path = f.write("large.iso", b"");
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(number(0)).unwrap();
    let mut at = 8;
    while at < packed.len() {
        let len = u32::from_le_bytes(packed[at + 8..at + 12].try_into().unwrap()) as usize;
        let block = &packed[at + 12..at + 12 + len];
        file.write_all_at(block, number(at)).unwrap();
        at += 12 + len;
    }
    let sizes = |doc: &ArchiveSnapshot| {
        let mut sizes: Vec<_> = (doc.entries.iter())
            .map(|row| (row.name.display.to_lowercase(), row.size))
            .collect();
        sizes.sort();
        sizes
    };
    let wanted = [
        ("exact.img", 4 << 30),
        ("large.img", 4300 << 20),
        ("small.txt", 20),
    ];
    let wanted = wanted.map(|(name, size)| (name.to_owned(), size));
    for (view, count) in [(None, false), (Some("iso9660"), true), (Some("udf"), false)] {
        let doc = open(&path, &budget(), view).unwrap();
        assert_eq!(sizes(&doc), wanted, "{view:?}");
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let fact = fact(&doc, "Files from UDF");
        assert_eq!(fact.is_some_and(|fact| fact.starts_with("2, ")), count);
    }
    // Without UDF the size is a sign by itself.
    let mut start = vec![0; 2 << 20];
    let read = std::fs::File::open(&path).unwrap();
    read.read_exact_at(&mut start, 0).unwrap();
    without_udf(&mut start);
    file.write_all_at(&start, 0).unwrap();
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "iso9660");
    let cut = doc.entries.iter().filter(|row| {
        row.warnings
            .iter()
            .any(|warning| warning.contains("largest size"))
    });
    assert_eq!(cut.count(), 2);
    assert!(doc.session.damage().unwrap().contains("can be cut"));
}

/// The part of a large file that ISO 9660 has can be in an image that was cut.
#[test]
fn a_cut_file_with_a_wrong_size_in_iso_9660_is_not_read() {
    let f = Folder::new();
    let mut data = image(BRIDGE);
    enlarge(&mut data, 9096, (1 << 32) + 9096);
    let doc = open(&f.write("cut", &data), &budget(), Some("iso9660")).unwrap();
    let id = entry(&doc, "Data/Samples.bin");
    assert!(read_entry(&doc, id).is_err());
    let size = doc.entry(id).unwrap().container.size;
    assert_eq!(size, Some((1 << 32) + 9096));
}

/// xorriso changes a file of a bridge disc in the ISO tree, and UDF keeps the
/// old one, which can be larger.
#[test]
fn a_file_that_was_changed_after_udf_was_written_is_the_one_of_iso_9660() {
    let f = Folder::new();
    let original = image(BRIDGE);
    let place = |data: &[u8], name| {
        let at = record(data, name);
        u32::from_le_bytes(data[at + 2..at + 6].try_into().unwrap())
    };
    let other = place(&original, b"SAMPLES.BIN;1");
    let start = other as usize * 2048;
    for (place, size) in [(Some(other), 9), (Some(other), 23), (None, 9), (Some(0), 0)] {
        for all in [23, (1 << 32) + 23] {
            let mut data = original.clone();
            enlarge(&mut data, 23, all);
            iso_record(&mut data, b"README.TXT;1", place, size);
            let doc = open(&f.write("changed", &data), &budget(), None).unwrap();
            let id = entry(&doc, "README.txt");
            let wanted = match place {
                Some(_) => &original[start..start + size as usize],
                None => b"ArcForge ",
            };
            assert_eq!(read_entry(&doc, id).unwrap(), wanted, "{place:?} {size}");
            assert_eq!(fact(&doc, "Files from UDF"), None);
            // The large file goes on behind the end of this image.
            assert_eq!(doc.warnings.is_empty(), all == 23, "{:?}", doc.warnings);
        }
    }
}

#[test]
fn a_file_that_only_udf_has_is_named() {
    let f = Folder::new();
    let mut data = image(BRIDGE);
    let at = record(&data, b"README.TXT;1");
    // An associated file is not listed.
    data[at + 25] |= 4;
    let doc = open(&f.write("bridge", &data), &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "iso9660");
    let missing = |w: &String| w.contains("“README.txt”, which are not in this list");
    assert!(doc.warnings.iter().any(missing), "{:?}", doc.warnings);
}

/// Damage the descriptor that has the place of the top folder of UDF.
fn without_udf(data: &mut [u8]) {
    let at = (0..data.len())
        .step_by(2048)
        .find(|at| data[*at..at + 2] == 256u16.to_le_bytes())
        .unwrap();
    data[at + 40..at + 48].fill(0xff);
}

#[test]
fn a_damaged_udf_tree_is_mentioned_when_iso_9660_opens() {
    let f = Folder::new();
    let mut data = image(BRIDGE);
    without_udf(&mut data);
    let doc = open(&f.write("bridge", &data), &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "iso9660");
    check("bridge", &doc, true);
    let damage = doc.session.damage().unwrap();
    assert!(damage.contains("UDF"), "{damage}");
    assert!(!doc.session.contents_in_doubt());
}

/// Without UDF nothing says that a file has more than 4 GiB. More than that is
/// free behind it on the disc.
#[cfg(unix)]
#[test]
fn files_that_can_be_cut_are_named_when_udf_cannot_be_read() {
    let f = Folder::new();
    let mut data = image(BRIDGE);
    without_udf(&mut data);
    let last = (data.len() / 2048) as u32;
    let sectors = last + (1 << 21) + 1000;
    let both = |value: u32| [value.to_le_bytes(), value.to_be_bytes()].concat();
    // The file starts at the end of the small image, and the disc is larger.
    let at = record(&data, b"README.TXT;1");
    data[at + 2..at + 10].copy_from_slice(&both(last));
    data[32768 + 80..32768 + 88].copy_from_slice(&both(sectors));
    data.extend(b"ArcForge optical input\n");
    let path = f.write("large", &data);
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(u64::from(sectors) * 2048).unwrap();
    let doc = open(&path, &budget(), None).unwrap();
    let damage = doc.session.damage().unwrap();
    assert!(damage.contains("can be cut: “README.txt”"), "{damage}");
    let row = doc.entry(entry(&doc, "README.txt")).unwrap();
    assert!(row.warnings[0].contains("4 GiB"), "{:?}", row.warnings);
    let marked = doc.entries.iter().filter(|row| !row.warnings.is_empty());
    assert_eq!(marked.count(), 1);
    assert!(doc.session.contents_in_doubt());

    // A size of exactly 4 GiB is zero, and the file in front of it is whole.
    iso_record(&mut data, b"README.TXT;1", Some(last), 0);
    iso_record(&mut data, b"SAMPLES.BIN;1", Some(last - 1), 1);
    let path = f.write("exact", &data);
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(u64::from(sectors) * 2048).unwrap();
    let doc = open(&path, &budget(), None).unwrap();
    let marked = doc.entries.iter().filter(|row| !row.warnings.is_empty());
    let marked: Vec<_> = marked.map(|row| &*row.name.display).collect();
    assert_eq!(marked, ["README.txt"]);
}

#[test]
fn what_was_read_before_a_damaged_rock_ridge_entry_is_kept() {
    let f = Folder::new();
    // The data of a compressed file are never given as they are stored.
    let mut data = image(ZISOFS);
    let at = data.windows(4).position(|w| w == b"ZF\x10\x01").unwrap();
    data[at + 2] = 250;
    let doc = open(&f.write("zisofs", &data), &budget(), None).unwrap();
    let mut refused = Vec::new();
    for row in doc.entries.iter().filter(|row| !row.is_directory) {
        match read_entry(&doc, row.id) {
            Ok(bytes) => assert!(!bytes.starts_with(b"\x37\xe4\x53\x96")),
            Err(ArchiveError::InvalidArchive(reason)) => {
                assert!(reason.contains("compressed"), "{reason}");
                refused.push(row.name.display.as_str());
            }
            Err(error) => panic!("{error}"),
        }
    }
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(compressed_names().contains(&refused[0]), "{refused:?}");
    assert!(doc.session.damage().is_some());

    // The length of a part of the target.
    let mut data = image(ROCK);
    let at = (0..data.len() - 4)
        .find(|at| data[*at..].starts_with(b"SL") && data[at + 3] == 1)
        .unwrap();
    data[at + 6] = 250;
    let doc = open(&f.write("link", &data), &budget(), None).unwrap();
    let id = entry(&doc, "Link");
    assert_eq!(doc.entry(id).unwrap().kind, EntryKind::Symlink);
    let result = read_entry(&doc, id);
    assert!(
        matches!(&result, Err(ArchiveError::InvalidArchive(text)) if text.contains("target")),
        "{result:?}"
    );
}

fn compressed_names() -> [&'static str; 3] {
    ["README.txt", "Data/Samples.bin", "Data/Zeros.bin"]
}

#[test]
fn a_damaged_mark_of_rock_ridge_costs_no_names_and_no_contents() {
    let f = Folder::new();
    for (name, packed) in [("rock", ROCK), ("zisofs", ZISOFS)] {
        let mut data = image(packed);
        let marks: Vec<_> = (0..data.len() - 6)
            .filter(|at| data[*at..].starts_with(b"SP\x07\x01\xbe\xef"))
            .collect();
        for at in marks {
            data[at + 4] = 0;
        }
        let doc = open(&f.write(name, &data), &budget(), None).unwrap();
        assert_eq!(fact(&doc, "Names").as_deref(), Some("Rock Ridge"));
        assert!(doc.session.damage().unwrap().contains("Rock Ridge"));
        if name == "rock" {
            check(name, &doc, true);
        } else {
            zisofs(&doc);
        }
    }
}

#[test]
fn a_later_session_in_the_same_image_opens() {
    let f = Folder::new();
    let mut data = image(ROCK);
    data.resize(1000 * 2048, 0);
    data.extend(image(SESSION));
    let doc = open(&f.write("disc", &data), &budget(), None).unwrap();
    check("disc", &doc, true);
    assert!(fact(&doc, "Sessions").unwrap().starts_with("2. "));
    // It has no file of the first session.
    let [warning] = &doc.warnings[..] else {
        panic!("{:?}", doc.warnings);
    };
    assert!(warning.contains("--open-as disc-sessions"), "{warning}");
}

/// An extended attribute record is in front of the data, and the place of the
/// data does not count it.
#[test]
fn a_folder_can_have_an_extended_attribute_record() {
    let f = Folder::new();
    let mut data = image(PLAIN);
    let at = record(&data, b"DOCS");
    let place = u32::from_le_bytes(data[at + 2..at + 6].try_into().unwrap()) - 1;
    data[at + 1] = 1;
    data[at + 2..at + 6].copy_from_slice(&place.to_le_bytes());
    data[at + 6..at + 10].copy_from_slice(&place.to_be_bytes());
    let doc = open(&f.write("plain", &data), &budget(), None).unwrap();
    assert_eq!(doc.entries.len(), opened(&f, "plain", PLAIN).entries.len());
    assert!(doc.session.damage().is_none());
}

#[test]
fn an_image_that_was_cut_lists_its_files_and_marks_the_missing_ones() {
    let f = Folder::new();
    for (name, data, view) in [("iso", ROCK, "iso9660"), ("udf", UDF102, "udf")] {
        let whole = image(data);
        let doc = open(&f.write(name, &whole), &budget(), None).unwrap();
        let names: Vec<_> = doc.entries.iter().map(|e| e.name.display.clone()).collect();
        let samples = b"LakeLake";
        let at = whole.windows(8).position(|w| w == samples).unwrap();
        let path = f.write(&format!("{name}-cut"), &whole[..at + 5000]);
        let doc = open(&path, &budget(), Some(view)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let found: Vec<_> = doc.entries.iter().map(|e| e.name.display.clone()).collect();
        assert_eq!(found, names, "{name}");
        let id = entry(&doc, "Data/Samples.bin");
        let row = doc.entry(id).unwrap();
        assert!(!row.warnings.is_empty(), "{name}");
        assert_eq!(row.container.size, Some(9096), "{name}");
        assert!(matches!(
            read_entry(&doc, id),
            Err(ArchiveError::InvalidArchive(_))
        ));
        assert!(doc.session.damage().is_some(), "{name}");
        let read = doc
            .entries
            .iter()
            .filter(|row| read_entry(&doc, row.id).is_ok());
        assert!(read.count() > 12, "{name}");
    }
    // The folders come first. A part of them can be there.
    let whole = image(ROCK);
    for part in 20..48 {
        let path = f.write("part", &whole[..whole.len() * part / 48]);
        if let Ok(doc) = open(&path, &budget(), Some("iso9660")) {
            for row in &doc.entries {
                let _ = read_entry(&doc, row.id);
            }
        }
    }
}

/// Open `path` with the names in `encoding`.
pub(super) fn in_encoding(path: &Path, encoding: &str) -> ArchiveSnapshot {
    let mut names = FilenamePolicy::default();
    names.archive.encoding = crate::archive::FilenameEncoding::parse(encoding);
    assert!(names.archive.encoding.is_some());
    let (limits, budget) = (ArchiveLimits::default(), budget());
    let request = OpenRequest::new(&names, &limits, &budget);
    builtin_registry().open_request(path, &request).unwrap()
}

#[test]
fn names_that_are_not_utf_8_need_an_encoding() {
    use crate::archive::{NameState, registry::reinterpret};
    let f = Folder::new();
    let path = f.write("old.iso", &image(KOI8));
    let doc = open(&path, &budget(), None).unwrap();
    let states: Vec<_> = doc.entries.iter().map(|e| e.name.state).collect();
    assert_eq!(
        states,
        [
            NameState::Resolved,
            NameState::Provisional,
            NameState::Provisional
        ]
    );
    let names = |doc: &ArchiveSnapshot| -> Vec<String> {
        doc.entries.iter().map(|e| e.name.display.clone()).collect()
    };
    let wanted = ["Readme.txt", "Письма", "Письма/Привет.txt"];
    let chosen = in_encoding(&path, "koi8-r");
    assert_eq!(names(&chosen), wanted);
    assert!(
        chosen
            .entries
            .iter()
            .all(|e| e.name.state == NameState::Resolved)
    );
    assert_eq!(
        read_entry(&chosen, entry(&chosen, wanted[2])).unwrap(),
        wanted[2].as_bytes()
    );
    // The same for the open document.
    let again = reinterpret(&doc, &chosen.policy, &CancellationToken::new()).unwrap();
    assert_eq!(names(&again), wanted);
    // Names that say their encoding offer no choice.
    let doc = opened(&f, "new", ROCK);
    assert!(
        !doc.capabilities()
            .supports(ArchiveCapability::ReinterpretNames)
    );
}

#[test]
fn zisofs_blocks_decode_to_the_original_bytes() {
    let f = Folder::new();
    for (name, data) in [("zisofs", ZISOFS), ("zisofs2", ZISOFS2)] {
        zisofs(&opened(&f, name, data));
    }
    // Another method of the second version is named.
    let mut data = image(ZISOFS2);
    let at = data.windows(6).position(|w| w == b"ZF\x10\x02PZ").unwrap();
    data[at + 4..at + 6].copy_from_slice(b"XZ");
    let doc = open(&f.write("other", &data), &budget(), None).unwrap();
    let refused = |row: &&crate::archive::ArchiveEntry| matches!(read_entry(&doc, row.id), Err(ArchiveError::Unsupported(text)) if text.contains("zisofs2"));
    assert_eq!(doc.entries.iter().filter(refused).count(), 1);
}

fn zisofs(doc: &ArchiveSnapshot) {
    assert_eq!(
        read_entry(doc, entry(doc, "README.txt")).unwrap(),
        b"ArcForge optical input\n".repeat(400)
    );
    let zeros = read_entry(doc, entry(doc, "Data/Zeros.bin")).unwrap();
    assert_eq!(zeros.len(), 200_003);
    assert!(zeros[..200_000].iter().all(|b| *b == 0) && zeros.ends_with(b"end"));
    let samples = read_entry(doc, entry(doc, "Data/Samples.bin")).unwrap();
    assert_eq!(format!("{:x}", Sha256::digest(&samples)), SAMPLES);
    let id = entry(doc, "Data/Samples.bin");
    assert_eq!(
        doc.entry(id).unwrap().container.codec.as_deref(),
        Some("deflate")
    );
}

/// isohybrid writes an MBR whose partition covers the image.
fn hybrid(data: &[u8]) -> Vec<u8> {
    let mut bytes = image(data);
    bytes[446] = 0x80;
    bytes[450] = 0x17;
    bytes[454..458].copy_from_slice(&0u32.to_le_bytes());
    let sectors = (bytes.len() / 512) as u32;
    bytes[458..462].copy_from_slice(&sectors.to_le_bytes());
    bytes[510..512].copy_from_slice(&[0x55, 0xaa]);
    bytes
}

#[test]
fn a_hybrid_image_opens_its_file_system_before_its_partition_table() {
    let f = Folder::new();
    let b = budget();
    for (data, format) in [(ROCK, "iso9660"), (BRIDGE, "iso9660"), (UDF102, "udf")] {
        let path = f.write("hybrid", &hybrid(data));
        let detection = detect_file(&path, &b).unwrap();
        assert!(detection.find(format).is_ok(), "{format}");
        let doc = open(&path, &b, None).unwrap();
        assert_eq!(doc.capabilities().format.id, format);
        assert_eq!(
            read_entry(&doc, entry(&doc, "Docs/Guide.txt")).unwrap(),
            b"A file one folder down.\n"
        );
    }
}

#[test]
fn optical_links_and_specials_go_through_the_extraction_plan() {
    let f = Folder::new();
    let doc = opened(&f, "links", ROCK);
    let plan = plan_extraction(
        &doc,
        &ExtractionSelection::All,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let link = entry(&doc, "Link");
    assert!(plan.entries.iter().any(|e| e.entry_id == link));
}

/// The files and folders of `doc` with the permissions that an extraction gets.
fn permissions(doc: &ArchiveSnapshot) -> Vec<(&str, Option<u32>)> {
    let mut found: Vec<_> = (doc.entries.iter())
        .map(|row| (row.name.display.as_str(), row.posix_permissions))
        .collect();
    found.sort_unstable();
    found
}

/// The modes of the disc, as bsdtar, 7z and a mounted image show them (#1140). The
/// extraction decides what it applies of them.
#[test]
fn optical_files_have_the_permissions_that_their_disc_records() {
    let f = Folder::new();
    let recorded = [
        ("Fixed.txt", Some(0o444)),
        ("Own.txt", Some(0o600)),
        ("Plain.txt", Some(0o644)),
        ("Run.sh", Some(0o755)),
        ("Shared", Some(0o2775)),
        ("Special", Some(0o4755)),
    ];
    for (name, data) in [("rock", MODES), ("udf", MODES_UDF)] {
        let doc = opened(&f, name, data);
        assert_eq!(permissions(&doc), recorded, "{name}");
        assert_eq!(fact(&doc, "Permissions"), None);
    }
    // No Rock Ridge, so there is nothing to give.
    let doc = opened(&f, "plain", PLAIN);
    assert!(
        doc.entries
            .iter()
            .all(|row| row.posix_permissions.is_none())
    );
    // The UDF of a program that knows no owner.
    let doc = open(&f.write("bridge", &image(BRIDGE)), &budget(), Some("udf")).unwrap();
    assert!(
        doc.entries
            .iter()
            .all(|row| row.posix_permissions.is_none())
    );
    // Links have no permissions of their own.
    let doc = opened(&f, "links", ROCK);
    let given = |name: &str| doc.entry(entry(&doc, name)).unwrap().posix_permissions;
    assert_eq!(given("Link"), None);
    assert_eq!(given("README.txt"), Some(0o644));
}

/// A disc of `mkisofs -r` lets nobody write to anything, whatever the files had.
/// Files that are extracted from it are no more read-only than others.
#[test]
fn a_disc_without_any_write_permission_does_not_make_files_read_only() {
    let f = Folder::new();
    for (name, data, view, run) in [
        ("rock", MODES_DISC, None, 0o755),
        ("bridge", MODES_DISC_UDF, Some("iso9660"), 0o755),
        // genisoimage gives every file of its UDF the same mode.
        ("udf", MODES_DISC_UDF, Some("udf"), 0o644),
    ] {
        let doc = open(&f.write(name, &image(data)), &budget(), view).unwrap();
        let given = [
            ("Fixed.txt", Some(0o644)),
            ("Own.txt", Some(0o644)),
            ("Plain.txt", Some(0o644)),
            ("Run.sh", Some(run)),
            ("Shared", Some(0o755)),
            ("Special", Some(run)),
        ];
        assert_eq!(permissions(&doc), given, "{name}");
        // The list has what the disc says, and Info that this is not what is given.
        let plain = doc.entry(entry(&doc, "Plain.txt")).unwrap();
        assert_eq!(plain.unix_mode.unwrap() & 0o7777, 0o444, "{name}");
        assert!(fact(&doc, "Permissions").unwrap().contains("owner"));
    }
}

#[cfg(unix)]
#[test]
fn an_extraction_with_metadata_restores_the_permissions_of_a_disc() {
    use crate::archive::{ExtractionOptions, extract_archive_with};
    use std::os::unix::fs::PermissionsExt as _;
    let f = Folder::new();
    for (name, data, fixed) in [("rock", MODES, 0o400), ("disc", MODES_DISC, 0o600)] {
        let doc = opened(&f, name, data);
        let out = f.0.join(format!("{name}-out"));
        let report = extract_archive_with(
            &doc,
            &ExtractionSelection::All,
            &out,
            &ExtractionOptions {
                preserve_metadata: true,
                ..ExtractionOptions::default()
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.metadata.unwrap().permissions_restored, 6, "{name}");
        let owner = |file: &str| {
            let mode = fs::metadata(out.join(file)).unwrap().permissions().mode();
            // No special bit of a disc is ever given.
            assert_eq!(mode & 0o7000, 0, "{name} {file}");
            mode & 0o700
        };
        assert_eq!(owner("Fixed.txt"), fixed, "{name}");
        assert_eq!(owner("Plain.txt"), 0o600, "{name}");
        assert_eq!(owner("Run.sh"), 0o700, "{name}");
        assert_eq!(owner("Special"), 0o700, "{name}");
        assert_eq!(owner("Shared"), 0o700, "{name}");
    }
}

fn refused(data: &[u8], message: &str, unsupported: bool) {
    let t = Folder::new();
    let path = t.write("optical", data);
    let err = match open(&path, &budget(), None) {
        Err(ArchiveError::Unsupported(e)) if unsupported => e,
        Err(ArchiveError::InvalidArchive(e)) if !unsupported => e,
        Err(e) => panic!("wanted {message}, got {e}"),
        Ok(_) => panic!("accepted {message}"),
    };
    assert!(
        err.to_lowercase().contains(message),
        "wanted {message}, got {err}"
    );
}

/// The byte offset of the first directory record whose name is `name`.
fn record(bytes: &[u8], name: &[u8]) -> usize {
    let stored = [&[name.len() as u8], name].concat();
    let at = bytes.windows(stored.len()).position(|w| w == stored);
    at.unwrap_or_else(|| panic!("no record {name:?}")) - 32
}

/// The only entry of `doc` that cannot be read, with the reason.
fn unread(doc: &ArchiveSnapshot) -> (String, String) {
    let mut found = doc.entries.iter().filter_map(|row| {
        let reason = match read_entry(doc, row.id).err()? {
            ArchiveError::InvalidArchive(text) | ArchiveError::Unsupported(text) => text,
            other => other.to_string(),
        };
        Some((row.name.display.clone(), reason))
    });
    let first = found.next().expect("an entry that is not read");
    assert_eq!(found.next(), None);
    first
}

#[test]
fn what_is_wrong_with_one_item_of_an_iso_image_leaves_the_others_alone() {
    let f = Folder::new();
    let original = image(PLAIN);
    let count = opened(&f, "plain", PLAIN).entries.len();
    let changed = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut data = original.clone();
        change(&mut data);
        open(&f.write("changed", &data), &budget(), None).unwrap()
    };
    let doc = changed(&|data| {
        let at = record(data, b"README.TXT;1");
        data[at + 2..at + 6].copy_from_slice(&0x00ff_ffffu32.to_le_bytes());
    });
    assert_eq!(doc.entries.len(), count);
    let (name, reason) = unread(&doc);
    assert_eq!(name, "README.TXT");
    assert!(reason.contains("ends before"), "{reason}");
    assert!(doc.session.damage().is_some());

    let doc = changed(&|data| {
        let at = record(data, b"README.TXT;1");
        data[at + 26] = 1;
    });
    let (name, reason) = unread(&doc);
    assert_eq!(name, "README.TXT");
    assert!(reason.contains("interleaved"), "{reason}");

    // A folder that is the top folder again.
    let doc = changed(&|data| {
        let root = data[32768 + 158..32768 + 162].to_vec();
        let at = record(data, b"DOCS");
        data[at + 2..at + 6].copy_from_slice(&root);
    });
    assert_eq!(doc.entries.len(), count - 1);
    assert!(doc.session.damage().unwrap().contains("leads back"));

    let doc = changed(&|data| {
        let mut sector = 16;
        while data[sector * 2048] != 255 {
            sector += 1;
        }
        data[sector * 2048 + 1..sector * 2048 + 6].copy_from_slice(b"XXXXX");
    });
    assert_eq!(doc.entries.len(), count);
    assert!(doc.warnings[0].contains("no end"), "{:?}", doc.warnings);

    // Without the list of its files there is nothing to show.
    let mut data = original.clone();
    data.truncate(40000);
    refused(&data, "ends before the list", false);
}

#[test]
fn a_file_larger_than_one_extent_continues_in_the_next_record() {
    let mut data = image(PLAIN);
    let root = u32::from_le_bytes(data[32768 + 158..32768 + 162].try_into().unwrap()) as usize;
    let sector = root * 2048;
    let mut records = Vec::new();
    let mut at = sector;
    while data[at] != 0 {
        let len = usize::from(data[at]);
        records.push(data[at..at + len].to_vec());
        at += len;
    }
    let guide = {
        let docs = record(&data, b"DOCS");
        let lba = u32::from_le_bytes(data[docs + 2..docs + 6].try_into().unwrap()) as usize;
        let mut at = lba * 2048;
        while &data[at + 33..at + 33 + usize::from(data[at + 32])] != b"GUIDE.TXT;1" {
            at += usize::from(data[at]);
        }
        data[at..at + usize::from(data[at])].to_vec()
    };
    // README.TXT continues in a second record with the guide's extent.
    let readme = records
        .iter()
        .position(|r| &r[33..33 + usize::from(r[32])] == b"README.TXT;1")
        .unwrap();
    let mut second = records[readme].clone();
    second[2..10].copy_from_slice(&guide[2..10]);
    second[10..18].copy_from_slice(&guide[10..18]);
    records[readme][25] |= 0x80;
    records.insert(readme + 1, second);
    let rebuilt = records.concat();
    assert!(rebuilt.len() <= 2048);
    data[sector..sector + 2048].fill(0);
    data[sector..sector + rebuilt.len()].copy_from_slice(&rebuilt);
    let f = Folder::new();
    let doc = open(&f.write("multi", &data), &budget(), None).unwrap();
    assert_eq!(
        read_entry(&doc, entry(&doc, "README.TXT")).unwrap(),
        b"ArcForge optical input\nA file one folder down.\n"
    );
    // A final extent that still claims a successor is incomplete.
    let last = sector + records[..=readme + 1].iter().map(Vec::len).sum::<usize>()
        - records[readme + 1].len();
    data[last + 25] |= 0x80;
    let doc = open(&f.write("multi", &data), &budget(), None).unwrap();
    let (name, reason) = unread(&doc);
    assert_eq!(name, "README.TXT");
    assert!(reason.contains("last part"), "{reason}");
}

/// Recompute a UDF descriptor's tag checksum and body CRC in place.
fn retag(bytes: &mut [u8]) {
    let len = usize::from(u16::from_le_bytes([bytes[10], bytes[11]]));
    let mut crc = 0u16;
    for &b in &bytes[16..16 + len] {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    bytes[8..10].copy_from_slice(&crc.to_le_bytes());
    bytes[4] = 0;
    bytes[4] = bytes[..16].iter().fold(0u8, |a, b| a.wrapping_add(*b));
}

/// The logical volume descriptor of a UDF image with 2048-byte blocks.
fn logical_volume(bytes: &[u8]) -> usize {
    let anchor = 256 * 2048;
    let start = u32::from_le_bytes(bytes[anchor + 20..anchor + 24].try_into().unwrap()) as usize;
    (start..start + 16)
        .map(|s| s * 2048)
        .find(|at| bytes[*at] == 6 && bytes[at + 1] == 0)
        .expect("a logical volume descriptor")
}

#[test]
fn udf_refuses_bad_tags_and_partitions_it_cannot_read() {
    let original = image(UDF250);
    let lvd = logical_volume(&original);

    let mut data = original.clone();
    data[lvd + 300] ^= 0xff;
    let anchor = 256 * 2048;
    // Both copies of the sequence fail their CRC.
    let reserve =
        u32::from_le_bytes(data[anchor + 28..anchor + 32].try_into().unwrap()) as usize * 2048;
    let offset = lvd
        - u32::from_le_bytes(data[anchor + 20..anchor + 24].try_into().unwrap()) as usize * 2048;
    data[reserve + offset + 300] ^= 0xff;
    refused(&data, "crc mismatch", false);

    for (map, message) in [
        (&b"*UDF Sparable Partition"[..], "sparable"),
        (&b"*UDF Virtual Partition\0"[..], "virtual partitions"),
    ] {
        let mut data = original.clone();
        for base in [lvd, reserve + offset] {
            let maps = base + 440;
            let mut at = maps;
            while data[at] != 2 {
                at += usize::from(data[at + 1]);
            }
            data[at + 5..at + 28].copy_from_slice(map);
            retag(&mut data[base..base + 2048]);
        }
        refused(&data, message, true);
    }

    let mut data = original;
    data.truncate(300 * 2048);
    refused(&data, "unreadable udf metadata file", false);
    data.truncate(200 * 2048);
    refused(&data, "anchor", false);
}

/// Three sessions, each of which adds a file and changes another one, by
/// `research/optical-fixtures/sessions.py`.
const SESSIONS: [(&str, &[u8]); 2] = [
    ("genisoimage", optical!("sessions-genisoimage.iso")),
    ("xorriso", optical!("sessions-xorriso.iso")),
];
/// The sector where each one starts.
const STARTS: [usize; 3] = [0, 192, 384];

fn after_session(doc: &ArchiveSnapshot, session: usize) {
    let mut wanted = vec!["Folder", "Folder/deep.txt", "old.txt", "same.txt"];
    wanted.extend(["new.txt", "last.txt"].iter().take(session - 1));
    wanted.sort_unstable();
    let mut names: Vec<_> = doc.entries.iter().map(|row| &*row.name.display).collect();
    names.sort_unstable();
    assert_eq!(names, wanted, "session {session}");
    let read = |name| String::from_utf8(read_entry(doc, entry(doc, name)).unwrap()).unwrap();
    let version = ["First", "Second", "Third"][session - 1];
    assert_eq!(read("same.txt"), format!("{version} version.\n"));
    assert_eq!(read("old.txt"), "From the first session.\n");
    assert_eq!(read("Folder/deep.txt"), "In a folder.\n");
}

/// An operating system mounts the last session, which has all of the files.
#[test]
fn the_last_session_of_a_disc_opens_and_the_others_are_a_choice() {
    let f = Folder::new();
    for (tool, packed) in SESSIONS {
        let doc = opened(&f, tool, packed);
        after_session(&doc, 3);
        assert!(doc.warnings.is_empty(), "{tool}: {:?}", doc.warnings);
        assert!(fact(&doc, "Sessions").unwrap().starts_with("3. "));
        let choices = &doc.location.as_ref().unwrap().layers[0].alternatives;
        assert!(choices.iter().any(|choice| choice.id == "disc-sessions@0"));
        let path = f.0.join(tool);
        let all = open(&path, &budget(), Some("disc-sessions")).unwrap();
        let names: Vec<_> = all.entries.iter().map(|row| &*row.name.display).collect();
        assert_eq!(names, ["Session 1.iso", "Session 2.iso"]);
        for session in 1..=2 {
            let doc = nested(&all, session as u64 - 1, &budget(), None).unwrap();
            after_session(&doc, session);
            assert!(doc.warnings.is_empty(), "{tool}: {:?}", doc.warnings);
        }
    }
    let doc = opened(&f, "one", PLAIN);
    let choices = &doc.location.as_ref().unwrap().layers[0].alternatives;
    assert!(!choices.iter().any(|choice| choice.id.contains("sessions")));
}

#[test]
fn a_session_without_its_list_of_files_is_mentioned() {
    let f = Folder::new();
    for (tool, packed) in SESSIONS {
        // The descriptors of the third session are there, and its folders are
        // not.
        let data = image(packed);
        let path = f.write(tool, &data[..(STARTS[2] + 18) * 2048]);
        let doc = open(&path, &budget(), None).unwrap();
        after_session(&doc, 2);
        let follows = |w: &String| w.contains("follows at sector 384");
        assert!(doc.warnings.iter().any(follows), "{:?}", doc.warnings);
        // One session alone does not have the data of the earlier ones.
        let path = f.write(&format!("{tool}-last"), &data[STARTS[2] * 2048..]);
        let doc = open(&path, &budget(), None).unwrap();
        assert_eq!(
            read_entry(&doc, entry(&doc, "same.txt")).unwrap(),
            b"Third version.\n"
        );
        assert!(read_entry(&doc, entry(&doc, "old.txt")).is_err());
        assert!(doc.session.damage().unwrap().contains("earlier session"));
    }
    // An image behind another one is no session: its places count from its own
    // start.
    let one = image(PLAIN);
    let path = f.write("two", &[&one[..], &one].concat());
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.entries.len(), opened(&f, "one", PLAIN).entries.len());
    assert!(fact(&doc, "Sessions").is_none());
    let other = fact(&doc, "Other volume").unwrap();
    let start = format!("sector {}.", one.len() / 2048);
    assert!(other.contains(&start), "{other}");
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

/// A sector of a CD with its place on the disc.
fn raw_sector(place: usize, data: &[u8]) -> Vec<u8> {
    let bcd = |n: usize| (n / 10 * 16 + n % 10) as u8;
    let frame = place + 150;
    let mut sector = vec![0; 2352];
    sector[1..11].fill(0xff);
    sector[12..16].copy_from_slice(&[bcd(frame / 4500), bcd(frame / 75 % 60), bcd(frame % 75), 1]);
    sector[16..2064].copy_from_slice(data);
    let mut check = 0u32;
    for byte in &sector[..2064] {
        check ^= u32::from(*byte);
        for _ in 0..8 {
            check = check >> 1 ^ if check & 1 == 1 { 0xd801_8001 } else { 0 };
        }
    }
    sector[2064..2068].copy_from_slice(&check.to_le_bytes());
    sector
}

/// A copy of a disc can have all sessions in one track, and it can leave out
/// what is between them.
#[test]
fn the_sessions_in_raw_sectors_and_behind_a_sheet_are_found() {
    let f = Folder::new();
    for (tool, packed) in SESSIONS {
        let data = image(packed);
        let raw = |from: usize, end: usize| -> Vec<u8> {
            let sectors = data[from * 2048..end * 2048].chunks(2048);
            (from..)
                .zip(sectors)
                .flat_map(|(place, data)| raw_sector(place, data))
                .collect()
        };
        let count = data.len() / 2048;
        let last = |path: &Path, session: usize| {
            let disc = open(path, &budget(), None).unwrap();
            let doc = nested(&disc, disc.entries.last().unwrap().id, &budget(), None).unwrap();
            after_session(&doc, session);
            assert!(doc.warnings.is_empty(), "{tool}: {:?}", doc.warnings);
        };
        last(&f.write("alone.bin", &raw(0, count)), 3);
        f.write("disc.iso", &data);
        for (file, mode) in [("alone.bin", "MODE1/2352"), ("disc.iso", "MODE1/2048")] {
            let sheet =
                format!("FILE \"{file}\" BINARY\n  TRACK 01 {mode}\n    INDEX 01 00:00:00\n");
            last(&f.write("disc.cue", sheet.as_bytes()), 3);
        }
        // An image that was written to another place than it was made for counts
        // from its own start.
        let moved: Vec<u8> = (100..)
            .zip(data.chunks(2048))
            .flat_map(|(place, data)| raw_sector(place, data))
            .collect();
        last(&f.write("moved.bin", &moved), 3);
        // The first session ends before the next one starts.
        let size = 16 * 2048 + 80;
        let end = u32::from_le_bytes(data[size..size + 4].try_into().unwrap()) as usize;
        assert!(end < STARTS[1]);
        let short = [raw(0, end), raw(STARTS[1], STARTS[2])].concat();
        last(&f.write("short.bin", &short), 2);
        let sheet = format!(
            "FILE \"short.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n  TRACK 02 MODE1/2352\n    INDEX 01 00:{:02}:{:02}\n",
            end / 75,
            end % 75
        );
        last(&f.write("short.cue", sheet.as_bytes()), 2);
    }
}

/// The tracks of a CUE sheet have the sessions in files of their own.
#[test]
fn the_last_track_of_a_sheet_has_the_files_of_all_sessions() {
    let f = Folder::new();
    for (tool, packed) in SESSIONS {
        let data = image(packed);
        let mut sheet = String::new();
        for (n, start) in STARTS.iter().enumerate() {
            let end = STARTS.get(n + 1).map_or(data.len(), |next| next * 2048);
            f.write(&format!("{tool}{n}.bin"), &data[start * 2048..end]);
            sheet.push_str(&format!(
                "REM SESSION {0:02}\nFILE \"{tool}{n}.bin\" BINARY\n  TRACK {0:02} MODE1/2048\n    INDEX 01 00:00:00\n",
                n + 1
            ));
        }
        let disc = open(&f.write("disc.cue", sheet.as_bytes()), &budget(), None).unwrap();
        for session in 1..=3 {
            let doc = nested(&disc, session as u64 - 1, &budget(), None).unwrap();
            after_session(&doc, session);
        }
    }
}
