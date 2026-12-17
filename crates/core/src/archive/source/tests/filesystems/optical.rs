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
        let doc = opened(&f, name, data);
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
    let doc = opened(&f, "bridge", BRIDGE);
    let readme = doc.entry(entry(&doc, "README.txt")).unwrap();
    assert_eq!(readme.modified_time.utc_seconds, Some(STAMP));
}

#[test]
fn zisofs_blocks_decode_to_the_original_bytes() {
    let f = Folder::new();
    let doc = opened(&f, "zisofs", ZISOFS);
    assert_eq!(
        read_entry(&doc, entry(&doc, "README.txt")).unwrap(),
        b"ArcForge optical input\n".repeat(400)
    );
    let zeros = read_entry(&doc, entry(&doc, "Data/Zeros.bin")).unwrap();
    assert_eq!(zeros.len(), 200_003);
    assert!(zeros[..200_000].iter().all(|b| *b == 0) && zeros.ends_with(b"end"));
    let samples = read_entry(&doc, entry(&doc, "Data/Samples.bin")).unwrap();
    assert_eq!(format!("{:x}", Sha256::digest(&samples)), SAMPLES);
    let id = entry(&doc, "Data/Samples.bin");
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
    for (data, format) in [(ROCK, "iso9660"), (BRIDGE, "udf")] {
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

/// The first directory record whose name is `name` in the root of a plain
/// ISO 9660 image: its byte offset.
fn record(bytes: &[u8], name: &[u8]) -> usize {
    let root = u32::from_le_bytes(bytes[32768 + 158..32768 + 162].try_into().unwrap());
    let mut at = root as usize * 2048;
    loop {
        let len = usize::from(bytes[at]);
        assert!(len > 0, "no record {name:?}");
        if &bytes[at + 33..at + 33 + usize::from(bytes[at + 32])] == name {
            return at;
        }
        at += len;
    }
}

#[test]
fn iso_9660_refuses_bad_extents_cycles_and_unterminated_descriptors() {
    let original = image(PLAIN);
    let mut data = original.clone();
    let at = record(&data, b"README.TXT;1");
    data[at + 2..at + 6].copy_from_slice(&0x00ff_ffffu32.to_le_bytes());
    refused(&data, "outside its container", false);

    let mut data = original.clone();
    let root = data[32768 + 158..32768 + 162].to_vec();
    let at = record(&data, b"DOCS");
    data[at + 2..at + 6].copy_from_slice(&root);
    refused(&data, "cyclic", false);

    let mut data = original.clone();
    let mut sector = 16;
    while data[sector * 2048] != 255 {
        sector += 1;
    }
    data[sector * 2048 + 1..sector * 2048 + 6].copy_from_slice(b"XXXXX");
    refused(&data, "unterminated", false);

    let mut data = original.clone();
    let at = record(&data, b"README.TXT;1");
    data[at + 26] = 1;
    refused(&data, "interleaved", true);

    let mut data = original;
    data.truncate(40000);
    refused(&data, "outside its container", false);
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
    refused(&data, "multi-extent", false);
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
