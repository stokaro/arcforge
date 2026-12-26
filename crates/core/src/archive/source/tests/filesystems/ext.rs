use super::*;
use crate::archive::{EntryKind, EntryLink, FormatDetail};

const MULTI: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/ext4-1024-multi.img.gz");

#[test]
fn ext4_reserves_backup_descriptors_without_treating_the_group_as_file_data() {
    let f = Folder::new();
    let data = image(MULTI);
    assert_eq!(data[2048 + 3 * 64 + 18] & 2, 2);
    let doc = open(&f.write("multi", &data), &budget(), None).unwrap();
    assert_eq!(doc.entries.len(), 6);
    assert_eq!(
        read_entry(&doc, entry(&doc, "Cards/Field notes.txt")).unwrap(),
        b"Blue notes.\n"
    );
}

#[test]
fn ext_boot_bytes_do_not_disguise_the_superblock() {
    let mut b = image(EXT2);
    b[0] = 0xeb;
    let f = Folder::new();
    let doc = open(&f.write("boot", &b), &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "ext2");
    assert_eq!(doc.entries.len(), 6);
}

#[test]
fn ext_directory_type_zero_defers_to_the_child_inode() {
    let mut b = image(EXT2);
    b[548 * 1024 + 44 + 7] = 0;
    let f = Folder::new();
    let doc = open(&f.write("omitted", &b), &budget(), None).unwrap();
    assert!(doc.entry(entry(&doc, "Cards")).unwrap().is_directory);
    assert_eq!(
        read_entry(&doc, entry(&doc, "Cards/Field notes.txt")).unwrap(),
        b"Blue notes.\n"
    );
}

const EXT2: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/ext2-1024.img.gz");
const EXT3: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/ext3-1024.img.gz");
const EXT4: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/ext4-1024.img.gz");
const WIDE: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/ext4-4096.img.gz");

#[test]
fn detects_each_ext_layout_and_reads_indirect_blocks_extents_and_holes() {
    for (sample, format) in [
        (EXT2, "ext2"),
        (EXT3, "ext3"),
        (EXT4, "ext4"),
        (WIDE, "ext4"),
    ] {
        let f = Folder::new();
        let data = image(sample);
        let path = f.write("anonymous", &data);
        let b = budget();
        let detection = detect_file(&path, &b).unwrap();
        assert_eq!(detection.find(format).unwrap().format, format);
        assert!(detection.find("raw-disk").is_ok());
        let doc = open(&path, &b, None).unwrap();
        assert_eq!(doc.capabilities().format.id, format);
        assert!(!doc.capabilities().format.write);
        assert_eq!(doc.entries.len(), 6);
        for folder in ["lost+found", "Cards", "Unused"] {
            assert!(doc.entry(entry(&doc, folder)).unwrap().is_directory);
        }
        let note = entry(&doc, "Cards/Field notes.txt");
        assert_eq!(
            doc.entry(note).unwrap().modified_time.utc_seconds,
            Some(1768566600)
        );
        assert_eq!(read_entry(&doc, note).unwrap(), b"Blue notes.\n");
        assert_eq!(
            read_entry(&doc, entry(&doc, "Palette.bin")).unwrap(),
            (0u8..=255).cycle().take(24832).collect::<Vec<_>>()
        );
        let id = entry(&doc, "Sparse");
        let mut sparse = vec![0; 18436];
        sparse[..6].copy_from_slice(b"header");
        sparse[18432..].copy_from_slice(b"tail");
        assert_eq!(read_entry(&doc, id).unwrap(), sparse);
        let cancel = CancellationToken::new();
        let limits = StreamLimits {
            max_total_bytes: 18435,
            ..Default::default()
        };
        let mut reader = begin_stream(&doc, &limits, &cancel).unwrap();
        let mut output = Vec::new();
        assert!(matches!(
            reader.copy_entry(id, &mut output, &mut |_| {}),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert!(output.is_empty());
        assert_eq!(fs::read(path).unwrap(), data);
    }
}

/// The volumes of research/disk-fixtures/ext_features.py.
const DEFAULT: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/ext4-default.img.gz");
const INLINE: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/ext4-inline.img.gz");
const CLUSTERS: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/ext4-clusters.img.gz");
const GROUPS: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/ext4-groups.img.gz");
const LARGE_BLOCKS: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/ext4-blocks-64k.img.gz");
const CRC16: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/ext4-crc16.img.gz");
const REVISION_0: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/ext2-revision-0.img.gz");

fn open_bytes(data: &[u8]) -> Result<(Folder, ArchiveSnapshot), ArchiveError> {
    let folder = Folder::new();
    let path = folder.write("volume", data);
    let doc = open(&path, &budget(), None)?;
    Ok((folder, doc))
}

fn details(doc: &ArchiveSnapshot, id: Option<EntryId>) -> Vec<FormatDetail> {
    doc.session.metadata_properties(id).format_details
}

pub(super) fn detail(doc: &ArchiveSnapshot, name: &str, label: &str) -> Option<String> {
    details(doc, Some(entry(doc, name)))
        .into_iter()
        .find(|detail| detail.label == label)
        .map(|detail| detail.value)
}

pub(super) fn fact(doc: &ArchiveSnapshot, label: &str) -> Option<String> {
    details(doc, None)
        .into_iter()
        .find(|detail| detail.label == label)
        .map(|detail| detail.value)
}

/// What debugfs reads from a volume, which the generator recorded.
fn recorded(volume: &str) -> serde_json::Map<String, serde_json::Value> {
    let all: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../../tests/fixtures/disk/ext-features.json"
    ))
    .unwrap();
    all[volume].as_object().unwrap().clone()
}

#[test]
fn every_item_of_a_linux_volume_equals_what_debugfs_reads() {
    use sha2::Digest as _;
    for (sample, volume, format) in [
        (DEFAULT, "ext4-default.img", "ext4"),
        (INLINE, "ext4-inline.img", "ext4"),
        (CLUSTERS, "ext4-clusters.img", "ext4"),
        (GROUPS, "ext4-groups.img", "ext4"),
        (LARGE_BLOCKS, "ext4-blocks-64k.img", "ext4"),
        (CRC16, "ext4-crc16.img", "ext4"),
        (REVISION_0, "ext2-revision-0.img", "ext2"),
    ] {
        let (_folder, doc) = open_bytes(&image(sample)).unwrap();
        assert_eq!(doc.capabilities().format.id, format, "{volume}");
        assert_eq!(doc.session.damage(), None, "{volume}");
        assert_eq!(fact(&doc, "State").as_deref(), Some("Clean"), "{volume}");
        let want = recorded(volume);
        let many = |e: &&crate::archive::ArchiveEntry| {
            let name = &e.name.display;
            name.starts_with("many/") || name.starts_with("Many/")
        };
        let listed = doc.entries.iter().filter(|e| !many(e)).count();
        assert_eq!(listed, want.len(), "{volume}");
        for (n, row) in doc.entries.iter().filter(many).enumerate() {
            let number: usize = row.name.display[row.name.display.len() - 8..][..4]
                .parse()
                .unwrap();
            assert!(n < 700);
            assert_eq!(
                read_entry(&doc, row.id).unwrap(),
                format!("{number}\n").as_bytes()
            );
        }
        let mut seen = std::collections::HashSet::new();
        let mut order: Vec<_> = want.iter().collect();
        // The record spells bytes that are no text as Python does.
        let shown = |name: &str| name.replace("\\xe4\\xf6", "\u{FFFD}\u{FFFD}");
        order.sort_by_key(|(name, _)| entry(&doc, &shown(name)));
        for (name, item) in order {
            let name = &shown(name);
            let context = format!("{volume}: {name}");
            let row = doc.entry(entry(&doc, name)).unwrap();
            let number = |key: &str| item[key].as_i64().unwrap();
            let info = |label| detail(&doc, name, label);
            assert_eq!(row.unix_mode, Some(number("mode") as u32), "{context}");
            assert_eq!(
                row.modified_time.utc_seconds,
                Some(number("modified")),
                "{context}"
            );
            assert_eq!(info("Inode"), Some(number("inode").to_string()));
            assert_eq!(info("User ID"), Some(number("uid").to_string()));
            assert_eq!(info("Group ID"), Some(number("gid").to_string()));
            assert_eq!(
                info("Device").as_deref(),
                item.get("device").and_then(|d| d.as_str()),
                "{context}"
            );
            let attributes = item.get("attributes").map(|list| {
                let list = list.as_array().unwrap();
                let list: Vec<&str> = list.iter().map(|a| a.as_str().unwrap()).collect();
                list.join("; ")
            });
            assert_eq!(info("Extended attributes"), attributes, "{context}");
            let kind = match number("mode") >> 12 {
                4 => EntryKind::Directory,
                8 => EntryKind::File,
                10 => EntryKind::Symlink,
                _ => EntryKind::Special,
            };
            assert_eq!(row.kind, kind, "{context}");
            assert_eq!(row.warnings, [""; 0], "{context}");
            if kind == EntryKind::Symlink {
                let target = item["target"].as_str().unwrap();
                assert_eq!(
                    row.link,
                    Some(EntryLink::Symbolic {
                        target: Some(target.into()),
                        directory: None,
                        junction: false
                    })
                );
                assert_eq!(read_entry(&doc, row.id).unwrap(), target.as_bytes());
            }
            if kind != EntryKind::File {
                continue;
            }
            let data = read_entry(&doc, row.id).unwrap();
            assert_eq!(data.len() as i64, number("size"), "{context}");
            let digest: String = sha2::Sha256::digest(&data)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert_eq!(digest, item["sha256"].as_str().unwrap(), "{context}");
            // The second name of an inode is a link to the first.
            let first = seen.insert(number("inode"));
            assert_eq!(
                matches!(row.link, Some(EntryLink::HardLink { .. })),
                !first,
                "{context}"
            );
        }
    }
}

#[test]
fn ext_names_the_features_and_says_when_a_name_is_no_text() {
    let (_folder, doc) = open_bytes(&image(DEFAULT)).unwrap();
    assert_eq!(fact(&doc, "Volume name").as_deref(), Some("Fotos ä"));
    let features = fact(&doc, "Features").unwrap();
    for name in ["has_journal", "orphan_file", "dir_index", "metadata_csum"] {
        assert!(features.contains(name), "{features}");
    }
    let name = "names/latin-\u{FFFD}\u{FFFD}.txt";
    let row = doc.entry(entry(&doc, name)).unwrap();
    assert_eq!(row.name.state, crate::archive::NameState::Resolved);
    assert_eq!(read_entry(&doc, row.id).unwrap(), b"2\n");
    // The folder of 700 names has an index, and inline data stays in inodes.
    let flags = |doc: &ArchiveSnapshot, name: &str| {
        let text = detail(doc, name, "Flags").unwrap();
        u32::from_str_radix(&text[2..], 16).unwrap()
    };
    assert_eq!(flags(&doc, "many") & 0x1000, 0x1000);
    let (_folder, doc) = open_bytes(&image(INLINE)).unwrap();
    for name in ["short", "exact", "longer", "folder", "link"] {
        assert_eq!(flags(&doc, name) & 0x1000_0000, 0x1000_0000, "{name}");
    }
    assert_eq!(flags(&doc, "outside") & 0x1000_0000, 0);
}

/// A volume whose checksums are left out, so that a test can change it.
fn without_checksums(sample: &[u8]) -> Vec<u8> {
    let mut data = image(sample);
    data[1024 + 101] &= !4;
    data[1024 + 97] &= !0x20;
    data
}

/// Open a changed volume, and return why the item `name` is not read. Every
/// other file still has its contents.
fn problem(data: &[u8], name: &str) -> String {
    let (_folder, doc) = open_bytes(data).unwrap();
    for (other, contents) in [
        ("Cards/Field notes.txt", b"Blue notes.\n".to_vec()),
        (
            "Palette.bin",
            (0u8..=255).cycle().take(24832).collect::<Vec<_>>(),
        ),
    ] {
        if other != name && !name.starts_with("Cards") {
            assert_eq!(read_entry(&doc, entry(&doc, other)).unwrap(), contents);
        }
    }
    let id = entry(&doc, name);
    let reason = detail(&doc, name, "Not read").unwrap();
    match read_entry(&doc, id) {
        Err(ArchiveError::InvalidArchive(text)) => assert_eq!(text, reason),
        other => panic!("{name}: {other:?}"),
    }
    assert!(doc.entry(id).unwrap().warnings.contains(&reason));
    reason
}

/// Where the inode of an item is in an image.
fn inode_at(data: &[u8], name: &str) -> usize {
    let (_folder, doc) = open_bytes(data).unwrap();
    doc.entry(entry(&doc, name)).unwrap().local_header_offset as usize
}

fn word(data: &[u8], at: usize) -> usize {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize
}

#[test]
fn a_damaged_ext_item_is_marked_and_the_others_are_read() {
    let original = image(EXT2);
    let root = 548 * 1024;
    let palette = inode_at(&original, "Palette.bin");
    let sparse = inode_at(&original, "Sparse");
    // The blocks that the map of the palette continues in.
    let indirect = word(&original, palette + 88);
    for (at, value, name, why) in [
        (root + 60, 2500, "Palette.bin", "no inode 2500"),
        (palette + 40, 548, "Palette.bin", "another item"),
        (palette + 40, 34, "Palette.bin", "another item"),
        (palette + 40, 9000, "Palette.bin", "out of range"),
        (palette + 88, 8192, "Palette.bin", "out of range"),
        (
            indirect * 1024,
            indirect as u32,
            "Palette.bin",
            "another item",
        ),
        (sparse + 108, 0xffff_ffff, "Sparse", "size"),
    ] {
        let mut b = original.clone();
        b[at..at + 4].copy_from_slice(&u32::to_le_bytes(value));
        let found = std::panic::catch_unwind(|| problem(&b, name));
        let found = found.unwrap_or_else(|_| panic!("{name} at {at}: expected {why}"));
        assert!(found.contains(why), "{found}: wanted {why}");
    }
    let mut b = original.clone();
    b[palette + 26] = 0;
    assert!(problem(&b, "Palette.bin").contains("deleted"));
    // A folder inside itself, and a reserved inode.
    for (inode, why) in [(2, "another place"), (8, "reserved")] {
        let mut b = original.clone();
        b[root + 44] = inode;
        let (_folder, doc) = open_bytes(&b).unwrap();
        assert!(detail(&doc, "Cards", "Not read").unwrap().contains(why));
        let palette = read_entry(&doc, entry(&doc, "Palette.bin")).unwrap();
        assert_eq!(palette.len(), 24832);
    }
}

#[test]
fn a_damaged_ext_folder_shows_the_names_before_the_damage() {
    let mut b = image(EXT2);
    // The record of Palette.bin has no length.
    b[548 * 1024 + 48..548 * 1024 + 50].fill(0);
    let (_folder, doc) = open_bytes(&b).unwrap();
    assert!(doc.entry(entry(&doc, "lost+found")).unwrap().is_directory);
    let damage = doc.session.damage().unwrap();
    assert!(
        damage.contains("top folder") && damage.contains("block 0"),
        "{damage}"
    );
    assert!(doc.warnings.iter().any(|w| w.contains("can be missing")));
}

#[test]
fn an_ext_superblock_that_contradicts_itself_refuses_the_volume() {
    let original = image(EXT2);
    for (at, value, why) in [
        (1024 + 32, 0, "wrong sizes"),
        (1024 + 40, 0, "wrong sizes"),
        (1024 + 4, 0xffff_ff00, "inode groups"),
        (2048 + 8, 0x7fff_ffff, "inode table"),
    ] {
        let mut b = original.clone();
        b[at..at + 4].copy_from_slice(&u32::to_le_bytes(value));
        invalid(&b, why);
    }
    let mut b = original;
    b[1024 + 76] = 7;
    match open_bytes(&b) {
        Err(ArchiveError::Unsupported(text)) => assert!(text.contains("revision 7"), "{text}"),
        other => panic!("{:?}", other.map(|(_, doc)| doc.entries.len())),
    }
}

#[test]
fn a_cut_ext_volume_opens_and_marks_what_is_past_the_end() {
    let data = image(EXT4);
    let (_folder, doc) = open_bytes(&data[..data.len() - 1]).unwrap();
    assert!(doc.session.damage().unwrap().contains("image ends"));
    assert_eq!(
        read_entry(&doc, entry(&doc, "Cards/Field notes.txt")).unwrap(),
        b"Blue notes.\n"
    );
    // Cut before the data of the files, after the inodes.
    let data = image(DEFAULT);
    let mut reached = 0;
    for part in 1..8 {
        let Ok((_folder, doc)) = open_bytes(&data[..data.len() * part / 8]) else {
            continue;
        };
        reached += 1;
        assert!(doc.session.damage().is_some());
        for row in doc.entries.iter().filter(|e| e.kind == EntryKind::File) {
            match read_entry(&doc, row.id) {
                Ok(_) => {}
                Err(ArchiveError::InvalidArchive(_)) => assert!(!row.warnings.is_empty()),
                Err(error) => panic!("{}: {error}", row.name.display),
            }
        }
    }
    assert!(reached >= 6);
}

#[test]
fn ext4_checksums_mark_the_item_the_folder_or_the_group() {
    let data = image(EXT4);
    let mut b = data.clone();
    b[1024 + 120] ^= 1;
    invalid(&b, "superblock checksum");
    let mut b = data.clone();
    b[2048 + 12] ^= 1;
    invalid(&b, "block group");
    // The bitmaps say what is free, which a reader does not need.
    for at in [66 * 1024 + 205, 82 * 1024 + 2] {
        let mut b = data.clone();
        b[at] ^= 1;
        assert_eq!(open_bytes(&b).unwrap().1.session.damage(), None);
    }
    let mut b = data.clone();
    b[inode_at(&data, "Palette.bin") + 40] ^= 1;
    assert!(problem(&b, "Palette.bin").contains("checksum of its inode"));
    let mut b = data;
    b[67 * 1024 + 52] ^= 1;
    let (_folder, doc) = open_bytes(&b).unwrap();
    assert!(
        doc.session
            .damage()
            .unwrap()
            .contains("checksum of its block 0")
    );
    assert_eq!(doc.entries.len(), 6);
}

#[test]
fn ext4_checks_physical_and_logical_extent_bounds_even_without_checksums() {
    let base = without_checksums(EXT4);
    for (offset, bytes, why) in [
        (40, 0, "extent"),
        (42, 5, "extent"),
        (46, 8, "extent"),
        (56, 0, "extent"),
        (60, 8192, "out of range"),
        (64, 0, "extent"),
        (72, 1645, "another item"),
    ] {
        let mut b = base.clone();
        let at = 103936 + offset;
        b[at..at + 2].copy_from_slice(&u16::to_le_bytes(bytes));
        let found = problem(&b, "Sparse");
        assert!(found.contains(why), "{found}: wanted {why}");
    }
    // A preallocated, unwritten extent is logical zero, regardless of
    // previous bytes in the file backing this volume.
    let mut b = base;
    b[103936 + 57] |= 0x80;
    let (_folder, doc) = open_bytes(&b).unwrap();
    let bytes = read_entry(&doc, entry(&doc, "Sparse")).unwrap();
    assert!(bytes[..18432].iter().all(|&b| b == 0));
    assert_eq!(&bytes[18432..], b"tail");
}

#[test]
fn a_file_with_blocks_of_the_ext_journal_is_marked() {
    let mut b = image(EXT3);
    let number: usize = {
        let (_folder, doc) = open_bytes(&b).unwrap();
        detail(&doc, "Cards", "Inode").unwrap().parse().unwrap()
    };
    let journal = inode_at(&b, "Cards") - (number - 8) * 256;
    let block = word(&b, journal + 40) as u32 + 2;
    let at = inode_at(&b, "Palette.bin");
    b[at + 40..at + 44].copy_from_slice(&block.to_le_bytes());
    assert!(problem(&b, "Palette.bin").contains("another item"));
}

#[test]
fn a_block_of_zeros_in_an_ext_folder_is_damage_for_every_block_size() {
    // A length of 0 is a whole block only where a block is longer than the
    // field can say, and Linux writes 65535 for 64 KiB.
    for (sample, folder) in [(LARGE_BLOCKS, "Many"), (CRC16, "Many"), (DEFAULT, "many")] {
        let mut b = without_checksums(sample);
        let (_folder, doc) = open_bytes(&b).unwrap();
        let first = doc
            .entries
            .iter()
            .find(|row| row.name.display.starts_with(&format!("{folder}/")))
            .unwrap();
        let name = first.name.display.as_bytes()[folder.len() + 1..].to_vec();
        let at = b.windows(name.len()).position(|part| part == name).unwrap();
        let block = 1024 << word(&b, 1024 + 24);
        let start = at / block * block;
        b[start..start + block].fill(0);
        let (_folder, doc) = open_bytes(&b).unwrap();
        let damage = doc.session.damage().unwrap_or_default();
        assert!(damage.contains(&format!("“{folder}”")), "{block}: {damage}");
    }
}

#[test]
fn the_index_of_an_ext_folder_has_its_own_checksum() {
    let mut b = image(DEFAULT);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let inode = inode_at(&b, "many");
    // The extents of the folder are in one more block. The first block of the
    // folder has the index after the two links, a header and the counts.
    assert_eq!(b[inode + 40 + 6], 1);
    let extents = 1024 * word(&b, inode + 40 + 12 + 4);
    let start = 1024 * word(&b, extents + 12 + 8);
    assert_eq!(b[start + 29], 8);
    let count = usize::from(b[start + 34]);
    assert!(count > 1);
    b[start + 32 + 8 * count - 1] ^= 1;
    let (_folder, changed) = open_bytes(&b).unwrap();
    let damage = changed.session.damage().unwrap();
    assert!(
        damage.contains("“many”") && damage.contains("block 0"),
        "{damage}"
    );
    // The index is not needed for the names.
    assert_eq!(changed.entries.len(), doc.entries.len());
}

#[test]
fn an_unclean_ext_volume_opens_with_a_note() {
    for (at, byte, value, why) in [
        (1024 + 96, 4, 4, "does not replay"),
        (1024 + 96, 4, 4, "data of another file"),
        (1024 + 58, 1, 0, "Not unmounted cleanly"),
        (1024 + 58, 2, 2, "found errors"),
    ] {
        let mut b = image(EXT3);
        b[at] = b[at] & !byte | value;
        let (_folder, doc) = open_bytes(&b).unwrap();
        assert!(fact(&doc, "State").unwrap().contains(why));
        assert!(doc.warnings.iter().any(|w| w.contains(why)));
        assert_eq!(doc.session.damage(), None);
        assert_eq!(
            read_entry(&doc, entry(&doc, "Cards/Field notes.txt")).unwrap(),
            b"Blue notes.\n"
        );
    }
}

#[test]
fn an_unknown_ext_feature_is_named_and_only_an_incompatible_one_refuses() {
    for (at, bit, why) in [
        (1024 + 97, 0x10, "dirdata"),
        (1024 + 98, 0x80, "0x800000"),
        (1024 + 96, 8, "external journal"),
    ] {
        let mut b = without_checksums(EXT4);
        b[at] |= bit;
        match open_bytes(&b) {
            Err(ArchiveError::Unsupported(text)) => assert!(text.contains(why), "{text}"),
            other => panic!("{why}: {:?}", other.map(|(_, doc)| doc.entries.len())),
        }
    }
    for at in [1024 + 95, 1024 + 103] {
        let mut b = without_checksums(EXT4);
        b[at] |= 0x40;
        let (_folder, doc) = open_bytes(&b).unwrap();
        assert!(fact(&doc, "Features").unwrap().contains("flag 0x40000000"));
        assert_eq!(doc.entries.len(), 6);
    }
}

#[test]
fn encrypted_and_compressed_ext_files_are_marked_as_unsupported() {
    let refused = |data: &[u8], name: &str| {
        let (_folder, doc) = open_bytes(data).unwrap();
        let text = match read_entry(&doc, entry(&doc, name)) {
            Err(ArchiveError::Unsupported(text)) => text,
            other => panic!("{name}: {other:?}"),
        };
        assert_eq!(
            read_entry(&doc, entry(&doc, "Cards/Field notes.txt")).unwrap(),
            b"Blue notes.\n"
        );
        assert_eq!(
            doc.entry(entry(&doc, name)).unwrap().container.size,
            Some(24832)
        );
        text
    };
    let at = inode_at(&image(EXT2), "Palette.bin");
    let mut b = image(EXT2);
    b[at + 33] |= 8;
    assert!(refused(&b, "Palette.bin").contains("fscrypt"));
    let mut b = image(EXT2);
    b[at + 33] |= 2;
    b[1024 + 96] |= 1;
    assert!(refused(&b, "Palette.bin").contains("e2compr"));
}

#[test]
fn the_names_of_an_encrypted_ext_folder_are_numbers() {
    let mut b = image(EXT2);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let at = inode_at(&b, "Cards");
    let note = detail(&doc, "Cards/Field notes.txt", "Inode").unwrap();
    b[at + 33] |= 8;
    let (_folder, doc) = open_bytes(&b).unwrap();
    let name = format!("Cards/Encrypted item {note}");
    let row = doc.entry(entry(&doc, &name)).unwrap();
    assert!(row.warnings.iter().any(|w| w.contains("encrypted")));
    assert!(doc.entry(entry(&doc, "Cards")).unwrap().warnings[0].contains("fscrypt"));
}

#[test]
fn files_of_android_images_may_share_their_blocks() {
    // Two files whose maps have the same blocks. The map itself goes no
    // further than the inode, because only data can be shared.
    let mut b = image(EXT2);
    let (from, to) = (inode_at(&b, "Palette.bin"), inode_at(&b, "Sparse"));
    for at in [from, to] {
        b[at + 4..at + 8].copy_from_slice(&12288u32.to_le_bytes());
        b[at + 88..at + 100].fill(0);
    }
    b.copy_within(from + 40..from + 88, to + 40);
    let (_folder, doc) = open_bytes(&b).unwrap();
    for name in ["Palette.bin", "Sparse"] {
        let reason = detail(&doc, name, "Not read").unwrap();
        assert!(reason.contains("another item"), "{name}: {reason}");
        assert_eq!(
            doc.entry(entry(&doc, name)).unwrap().container.size,
            Some(12288)
        );
    }
    assert_eq!(doc.session.damage(), None);
    // The same if one of them is not read for another reason.
    let mut locked = b.clone();
    locked[from + 33] |= 8;
    let (_folder, doc) = open_bytes(&locked).unwrap();
    let reason = |name| detail(&doc, name, "Not read").unwrap();
    assert!(reason("Palette.bin").contains("fscrypt"));
    assert!(reason("Sparse").contains("another item"));
    b[1024 + 101] |= 0x40;
    let (_folder, doc) = open_bytes(&b).unwrap();
    let read = |name| read_entry(&doc, entry(&doc, name)).unwrap();
    assert_eq!(read("Palette.bin").len(), 12288);
    assert_eq!(read("Sparse"), read("Palette.bin"));
}

const DEEP: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/ext4-deep.img.gz");

#[test]
fn an_ext_folder_says_that_paths_in_it_are_too_long_for_the_list() {
    let (_folder, doc) = open_bytes(&image(DEEP)).unwrap();
    assert_eq!(doc.session.damage(), None);
    assert_eq!(read_entry(&doc, entry(&doc, "top")).unwrap(), b"top\n");
    // 17 folders of 250 characters: the last one is past the limit.
    let deepest = doc
        .entries
        .iter()
        .max_by_key(|row| row.name.display.len())
        .unwrap();
    assert_eq!(deepest.name.display.len(), 16 * 251 - 1);
    assert_eq!(deepest.kind, EntryKind::Directory);
    let reason = detail(&doc, &deepest.name.display, "Not read").unwrap();
    assert!(
        reason.starts_with("1 items") && reason.contains("4095"),
        "{reason}"
    );
    assert!(matches!(
        read_entry(&doc, deepest.id),
        Err(ArchiveError::Unsupported(_))
    ));
}

#[test]
fn impossible_sizes_of_ext_files_do_not_add_up() {
    let mut b = image(EXT2);
    for name in ["Palette.bin", "Sparse"] {
        let at = inode_at(&b, name);
        b[at + 111] = 0xff;
        let (_folder, doc) = open_bytes(&b).unwrap();
        assert!(detail(&doc, name, "Not read").unwrap().contains("size"));
        assert_eq!(doc.entry(entry(&doc, name)).unwrap().container.size, None);
    }
}

#[test]
fn every_name_of_a_damaged_ext_file_is_marked() {
    let mut b = image(REVISION_0);
    let (first, second) = ("Palette.bin", "Cards/Colors.bin");
    let at = inode_at(&b, first);
    assert_eq!(at, inode_at(&b, second));
    // Its first block is the one of the top folder, whose inode is number 2.
    let (_folder, doc) = open_bytes(&b).unwrap();
    let number: usize = detail(&doc, "Cards", "Inode").unwrap().parse().unwrap();
    let top = inode_at(&b, "Cards") - (number - 2) * 128;
    let block = word(&b, top + 40) as u32;
    b[at + 40..at + 44].copy_from_slice(&block.to_le_bytes());
    let (_folder, doc) = open_bytes(&b).unwrap();
    for name in [first, second] {
        let reason = detail(&doc, name, "Not read").unwrap();
        assert!(reason.contains("another item"), "{name}: {reason}");
    }
}

#[test]
fn an_ext_folder_is_read_although_an_old_file_points_to_its_block() {
    let mut b = image(EXT2);
    // The top folder comes first in the list, and the folder in it last.
    let (_folder, doc) = open_bytes(&b).unwrap();
    let number: usize = detail(&doc, "Cards", "Inode").unwrap().parse().unwrap();
    let cards = inode_at(&b, "Cards");
    let top = cards - (number - 2) * 256;
    let at = inode_at(&b, "Palette.bin");
    for (folder, name) in [(cards, "folder “Cards”"), (top, "top folder")] {
        let block = word(&b, folder + 40) as u32;
        b[at + 40..at + 44].copy_from_slice(&block.to_le_bytes());
        let (_folder, doc) = open_bytes(&b).unwrap();
        assert!(detail(&doc, "Palette.bin", "Not read").is_some());
        assert_eq!(
            read_entry(&doc, entry(&doc, "Cards/Field notes.txt")).unwrap(),
            b"Blue notes.\n"
        );
        let damage = doc.session.damage().unwrap();
        assert!(damage.contains(name), "{damage}");
    }
}

/// The CRC-32C state after `bytes`, not complemented, as ext4 keeps it.
fn crc32c(state: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(state, |state, byte| {
        (0..8).fold(state ^ u32::from(*byte), |s, _| {
            (s >> 1) ^ if s & 1 != 0 { 0x82f6_3b78 } else { 0 }
        })
    })
}

/// Give the inode at `at` of an ext4 volume its checksum again.
fn seal_inode(data: &mut [u8], at: usize, number: u32) {
    let seed = if data[1024 + 97] & 0x20 != 0 {
        u32::from_le_bytes(data[1024 + 624..1024 + 628].try_into().unwrap())
    } else {
        crc32c(u32::MAX, &data[1024 + 104..1024 + 120])
    };
    let inode = &mut data[at..at + 256];
    inode[124..126].fill(0);
    inode[130..132].fill(0);
    let state = crc32c(crc32c(seed, &number.to_le_bytes()), &inode[100..104]);
    let sum = crc32c(state, inode).to_le_bytes();
    inode[124..126].copy_from_slice(&sum[..2]);
    inode[130..132].copy_from_slice(&sum[2..]);
}

#[test]
fn an_inline_ext_folder_goes_on_in_its_attribute() {
    let mut b = image(INLINE);
    let (_folder, doc) = open_bytes(&b).unwrap();
    let at = inode_at(&b, "folder");
    let number = |name| detail(&doc, name, "Inode").unwrap().parse::<u32>().unwrap();
    // The attribute system.data has no value yet. Put a record at its end.
    let start = 128 + usize::from(b[at + 128]) + 4;
    let entry_at = at + start;
    assert_eq!((b[entry_at], b[entry_at + 1]), (4, 7));
    let value = 256 - start - 16;
    b[entry_at + 2..entry_at + 4].copy_from_slice(&(value as u16).to_le_bytes());
    b[entry_at + 8..entry_at + 12].copy_from_slice(&16u32.to_le_bytes());
    let mut record = number("short").to_le_bytes().to_vec();
    record.extend([16, 0, 5, 1]);
    record.extend(b"again\0\0\0");
    let to = entry_at + value;
    b[to..to + 16].copy_from_slice(&record);
    b[at + 4..at + 8].copy_from_slice(&76u32.to_le_bytes());
    seal_inode(&mut b, at, number("folder"));
    let (_folder, doc) = open_bytes(&b).unwrap();
    assert_eq!(doc.session.damage(), None);
    assert_eq!(read_entry(&doc, entry(&doc, "folder/a")).unwrap(), b"a\n");
    assert_eq!(
        read_entry(&doc, entry(&doc, "folder/again")).unwrap(),
        b"in the map\n"
    );
}

/// Change bytes at places that `seed` chooses and open what comes out. No
/// change may stop the reader with anything but an error of the archive.
pub(super) fn mutate(sample: &[u8], places: &[std::ops::Range<usize>], rounds: u64) {
    let original = image(sample);
    let folder = Folder::new();
    let mut opened = 0;
    for round in 0..rounds {
        let mut state = round.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut next = |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % bound as u64) as usize
        };
        let mut data = original.clone();
        for _ in 0..1 + next(4) {
            let place = places[next(places.len())].clone();
            let at = place.start + next(place.len());
            data[at] = match next(4) {
                0 => 0,
                1 => 0xff,
                2 => data[at] ^ (1 << next(8)),
                _ => next(256) as u8,
            };
        }
        let path = folder.write(&format!("volume-{round}"), &data);
        match open(&path, &budget(), None) {
            Ok(doc) => {
                opened += 1;
                for row in &doc.entries {
                    match read_entry(&doc, row.id) {
                        Ok(_) => {}
                        Err(
                            ArchiveError::InvalidArchive(_)
                            | ArchiveError::Unsupported(_)
                            | ArchiveError::LimitExceeded(_),
                        ) => {}
                        Err(error) => panic!("round {round}: {error:?}"),
                    }
                }
            }
            Err(
                ArchiveError::InvalidArchive(_)
                | ArchiveError::Unsupported(_)
                | ArchiveError::LimitExceeded(_)
                | ArchiveError::MemoryNeeded { .. },
            ) => {}
            Err(error) => panic!("round {round}: {error:?}"),
        }
        fs::remove_file(path).unwrap();
    }
    assert!(opened * 4 > rounds, "only {opened} of {rounds} opened");
}

/// Give every byte of `places` some extreme values, one at a time, in the
/// first part of a volume.
pub(super) fn extremes(data: &[u8], places: std::ops::Range<usize>) {
    let folder = Folder::new();
    for at in places {
        for value in [0, 1, 0x3f, 0x7f, 0x80, 0xc1, 0xff] {
            let mut data = data.to_vec();
            data[at] = value;
            let path = folder.write("volume", &data);
            // Every result but a panic is one a user can see.
            let _ = open(&path, &budget(), None);
        }
    }
}

#[test]
fn no_size_in_an_ext_superblock_is_trusted() {
    for sample in [EXT2, CLUSTERS, GROUPS, REVISION_0] {
        let mut data = image(sample);
        data.truncate(128 << 10);
        // Without the checksum every change reaches the reader.
        if sample != EXT2 && sample != REVISION_0 {
            data[1024 + 101] &= !4;
            data[1024 + 97] &= !0x20;
        }
        extremes(&data, 1024..1024 + 104);
        extremes(&data, 1024 + 254..1024 + 264);
        extremes(&data, 1024 + 336..1024 + 340);
    }
}

#[test]
fn changed_bytes_never_stop_the_ext_reader() {
    // The superblock and the group table, the inodes and the folders.
    mutate(
        EXT2,
        &[1024..2048 + 64, 39168..41000, 548 * 1024..549 * 1024],
        400,
    );
    let mut plain = Vec::new();
    {
        use std::io::Write as _;
        let mut packer = flate2::write::GzEncoder::new(&mut plain, flate2::Compression::fast());
        packer.write_all(&without_checksums(EXT4)).unwrap();
    }
    mutate(
        &plain,
        &[1024..2048 + 64, 102400..104500, 67 * 1024..68 * 1024],
        400,
    );
}
