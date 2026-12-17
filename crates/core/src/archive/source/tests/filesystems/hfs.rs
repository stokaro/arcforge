//! HFS (Mac OS Standard) samples that hfsutils made, with the forks and
//! Finder info that hfsutils and machfs both read from each file in
//! tests/fixtures/disk/hfs-standard.json.
use super::*;
use crate::archive::apple_double;
use sha2::{Digest, Sha256};

const HFS: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/hfs.img.gz");
const NAMES: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/hfs-names.img.gz");
const RECORD: &str = include_str!("../../../../../../../tests/fixtures/disk/hfs-standard.json");

fn be16(b: &[u8], at: usize) -> usize {
    u16::from_be_bytes([b[at], b[at + 1]]).into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Each item of `sample` as the record lists it, against the listing.
fn verify(doc: &ArchiveSnapshot, sample: &str) {
    assert_eq!(doc.capabilities().format.id, "hfs");
    assert!(!doc.capabilities().format.write);
    let record: serde_json::Value = serde_json::from_str(RECORD).unwrap();
    let image = &record["images"][sample];
    let items = image["entries"].as_array().unwrap();
    let listed = doc
        .entries
        .iter()
        .filter(|e| !e.name.display.contains("._"));
    assert_eq!(listed.count(), items.len());
    for item in items {
        let path = item["path"].as_str().unwrap();
        let found = doc.entry(entry(doc, path)).unwrap();
        assert_eq!(found.raw_name_hex, item["name"].as_str().unwrap(), "{path}");
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        let metadata = match parent {
            "" => format!("._{name}"),
            _ => format!("{parent}/._{name}"),
        };
        let has_metadata = doc.entries.iter().any(|e| e.name.display == metadata);
        if item["kind"] == "directory" {
            assert!(found.is_directory, "{path}");
            // hfsutils leaves the folders' Finder info empty.
            assert!(!has_metadata, "{path}");
            continue;
        }
        let data = read_entry(doc, found.id).unwrap();
        assert_eq!(data.len() as u64, item["size"].as_u64().unwrap(), "{path}");
        assert_eq!(sha256(&data), item["sha256"].as_str().unwrap(), "{path}");
        let info = item["finder_info"].as_str().unwrap();
        let resource = item["resource_size"].as_u64().unwrap();
        assert!(
            has_metadata,
            "{path}: every sample file has a type and creator"
        );
        let double = read_entry(doc, entry(doc, &metadata)).unwrap();
        // The layout ditto writes, from what both readers agree on.
        assert_eq!(
            sha256(&double),
            item["apple_double_sha256"].as_str().unwrap(),
            "{path}"
        );
        let parsed = apple_double::parse(&double).unwrap();
        assert_eq!(hex(parsed.finder_info.unwrap()), info, "{path}");
        match parsed.resource_fork {
            Some(fork) => assert_eq!(
                sha256(fork),
                item["resource_sha256"].as_str().unwrap(),
                "{path}"
            ),
            None => assert_eq!(resource, 0, "{path}"),
        }
        assert!(parsed.attributes.is_empty());
        assert_eq!(found.modified.as_deref(), Some("2026-01-16 12:30:00"));
        assert!(found.modified_time.utc_seconds.is_none(), "a local time");
        assert!(found.modified_time.dos_seconds.is_some());
    }
}

#[test]
fn hfs_lists_forks_finder_info_and_mac_roman_names_as_two_readers_do() {
    let dir = Folder::new();
    let file = dir.write("Field Kit.img", &image(HFS));
    assert!(detect_file(&file, &budget()).unwrap().find("hfs").is_ok());
    let doc = open(&file, &budget(), None).unwrap();
    verify(&doc, "hfs.img");
    let names: Vec<&str> = doc
        .entries
        .iter()
        .map(|e| e.name.display.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "Big",
            "._Big",
            "Blank",
            "._Blank",
            "Caf\u{e9} Notes",
            "._Caf\u{e9} Notes",
            "Docs",
            "Read Me",
            "._Read Me",
            "\u{3c0} Day",
            "._\u{3c0} Day",
            "Docs/Deep",
            "Docs/Empty",
            "Docs/Palette.bin",
            "Docs/._Palette.bin",
            "Docs/Deep/Note",
            "Docs/Deep/._Note",
        ]
    );
    // More extents than the three a catalog record holds.
    let big = read_entry(&doc, entry(&doc, "Big")).unwrap();
    let words: Vec<u8> = (0..3000)
        .flat_map(|n| format!("{n:05}\n").into_bytes())
        .collect();
    assert_eq!(big, words);
    let palette = doc
        .session
        .metadata_properties(Some(entry(&doc, "Docs/Palette.bin")))
        .format_details;
    let detail = |name: &str| {
        palette
            .iter()
            .find(|d| d.label == name)
            .map(|d| d.value.as_str())
    };
    assert_eq!(detail("File type"), Some("BINA"));
    assert_eq!(detail("Creator"), Some("hDmp"));
    assert_eq!(detail("Locked"), Some("Yes"));
    let facts = doc.session.metadata_properties(None).format_details;
    let fact = |name: &str| {
        facts
            .iter()
            .find(|d| d.label == name)
            .map(|d| d.value.as_str())
    };
    assert_eq!(fact("Volume name"), Some("Field Kit"));
    assert_eq!(fact("File system"), Some("HFS (Mac OS Standard)"));
    assert_eq!(fact("Names"), Some("Mac OS Roman"));
}

#[test]
fn an_hfs_slash_is_a_colon_and_the_apple_logo_is_private_use() {
    let dir = Folder::new();
    let doc = open(&dir.write("Names.img", &image(NAMES)), &budget(), None).unwrap();
    verify(&doc, "hfs-names.img");
    let names: Vec<&str> = doc
        .entries
        .iter()
        .map(|e| e.name.display.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "1:2 Scale",
            "._1:2 Scale",
            "\u{f8ff} Menu",
            "._\u{f8ff} Menu"
        ]
    );
    assert_eq!(doc.entries[0].raw_name_hex, hex(b"1/2 Scale"));
}

/// The master directory block, and where a B-tree's first leaf starts.
struct Layout {
    block: usize,
    first: usize,
}

impl Layout {
    fn of(b: &[u8]) -> Self {
        let m = 1024;
        let block = u32::from_be_bytes(b[m + 20..m + 24].try_into().unwrap()) as usize;
        Self {
            block,
            first: be16(b, m + 28) * 512,
        }
    }
    /// The first block of the extents (134) or catalog (150) file.
    fn tree(&self, b: &[u8], record: usize) -> usize {
        self.first + be16(b, 1024 + record) * self.block
    }
    fn leaf(&self, b: &[u8], record: usize) -> usize {
        let tree = self.tree(b, record);
        let first = u32::from_be_bytes(b[tree + 24..tree + 28].try_into().unwrap()) as usize;
        tree + first * 512
    }
}

/// The record of root-level file `name` in the HFS sample: its key is the
/// key length, a reserved byte, the parent ID and the name, padded to an
/// even size.
fn file_record(b: &[u8], name: &[u8]) -> usize {
    let mut pattern = 2u32.to_be_bytes().to_vec();
    pattern.push(name.len() as u8);
    pattern.extend_from_slice(name);
    let key = b.windows(pattern.len()).position(|w| w == pattern).unwrap() - 2;
    let record = key + ((1 + usize::from(b[key]) + 1) & !1);
    assert_eq!(b[record], 2, "a file record follows its key");
    record
}

#[test]
fn hfs_refuses_damaged_trees_extents_and_counts() {
    let original = image(HFS);
    let at = Layout::of(&original);
    let catalog = at.tree(&original, 150);
    let extents_leaf = at.leaf(&original, 134);
    // The only overflow record: its key's first fork block.
    let record = extents_leaf + be16(&original, extents_leaf + 510);
    assert_eq!(original[record], 7, "an HFS extent key is 7 bytes");
    let leaf = at.leaf(&original, 150);
    // The key of Docs in the root folder: its length (hfsutils pads keys to
    // an even size), a reserved byte, the parent ID and the name. The folder
    // record follows the pad byte.
    let key = b"\x0b\x00\x00\x00\x00\x02\x04Docs";
    let docs = original.windows(key.len()).position(|w| w == key).unwrap();
    let folder = docs + key.len() + 1;
    assert_eq!(original[folder], 1, "a folder record follows its key");
    let bitmap = be16(&original, 1024 + 14) * 512;
    let cases: [(usize, u8, &str); 9] = [
        (catalog + 33, 0x02, "b-tree size"),   // node size 512 -> 514
        (catalog + 8, 0x02, "header node"),    // header node kind
        (leaf + 8, 0x01, "leaf node"),         // leaf node kind
        (catalog + 23, 0x01, "leaf records"),  // leaf record count
        (record + 7, 0x01, "overflow record"), // first block it maps
        (folder + 5, 0x01, "valence"),         // Docs holds three items
        (1024 + 13, 0x01, "root folder counts"),
        (1024 + 87, 0x01, "file and folder counts"),
        (bitmap, 0xff, "unallocated"), // the first blocks hold the trees
    ];
    for (offset, change, reason) in cases {
        let mut b = original.clone();
        b[offset] ^= change;
        invalid(&b, reason);
    }
    // Docs takes ID 1, the root's parent, and holds one item: the root
    // folder would be inside it again.
    let mut cycle = original.clone();
    cycle[folder + 4..folder + 6].copy_from_slice(&1u16.to_be_bytes());
    cycle[folder + 6..folder + 10].copy_from_slice(&1u32.to_be_bytes());
    invalid(&cycle, "reserved id");
    // Blank's data fork names the blocks of Read Me's.
    let mut shared = original.clone();
    let (read_me, blank) = (
        file_record(&original, b"Read Me"),
        file_record(&original, b"Blank"),
    );
    for range in [26..34, 74..86] {
        let fork = original[read_me + range.start..read_me + range.end].to_vec();
        shared[blank + range.start..blank + range.end].copy_from_slice(&fork);
    }
    invalid(&shared, "share");
    let mut dirty = original.clone();
    dirty[1024 + 10] &= !1; // The volume was not unmounted cleanly.
    let f = Folder::new();
    match open(&f.write("volume", &dirty), &budget(), None) {
        Err(ArchiveError::Unsupported(message)) => {
            assert!(message.contains("not unmounted cleanly"), "{message}")
        }
        other => panic!("{:?}", other.map(|d| d.entries.len())),
    }
}
