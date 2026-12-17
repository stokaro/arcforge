use super::*;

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

#[test]
fn ext_inode_still_referenced_must_have_a_link() {
    let mut b = image(EXT2);
    b[39936 + 26] = 0;
    invalid(&b, "link");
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

#[test]
fn ext_does_not_trust_directory_inode_or_block_numbers() {
    let original = image(EXT2);
    invalid(&original[..original.len() - 1], "range");
    let root = 548 * 1024;
    for (at, value, why) in [
        (1024 + 32, 0, "group"),
        (1024 + 40, 0, "group"),
        (2048 + 8, 8192, "range"),
        (root + 44, 2, "cycle"),
        (root + 60, 2500, "inode"),
        (root + 48, 0, "directory"),
        (39936 + 40, 548, "overlap"),
        (39936 + 40, 34, "overlap"),
        (40192 + 88, 8192, "range"),
        (576 * 1024, 576, "overlap"),
        (40448 + 108, 0xffff_ffff, "size"),
    ] {
        let mut b = original.clone();
        b[at..at + 4].copy_from_slice(&u32::to_le_bytes(value));
        invalid(&b, why);
    }
    let mut b = original;
    b[35 * 1024 + 1] ^= 16;
    invalid(&b, "inode");
}

#[test]
fn ext4_validates_metadata_checksums_including_directory_and_bitmap() {
    let data = image(EXT4);
    for (at, what) in [
        (1024 + 120, "superblock"),
        (2048 + 12, "descriptor"),
        (66 * 1024 + 205, "block bitmap"),
        (82 * 1024 + 2, "inode bitmap"),
        (103424 + 40, "inode checksum"),
        (67 * 1024 + 52, "directory checksum"),
    ] {
        let mut b = data.clone();
        b[at] ^= 1;
        invalid(&b, what);
    }
}

#[test]
fn ext4_checks_physical_and_logical_extent_bounds_even_without_checksums() {
    let mut base = image(EXT4);
    base[1024 + 101] &= !4;
    base[1024 + 97] &= !0x20;
    for (offset, bytes, why) in [
        (40, 0, "extent"),
        (42, 5, "extent"),
        (46, 8, "extent"),
        (56, 0, "extent"),
        (60, 8192, "range"),
        (64, 0, "extent"),
        (72, 1645, "overlap"),
    ] {
        let mut b = base.clone();
        let at = 103936 + offset;
        b[at..at + 2].copy_from_slice(&u16::to_le_bytes(bytes));
        invalid(&b, why);
    }
    // A preallocated, unwritten extent is logical zero, regardless of
    // previous bytes in the file backing this volume.
    let mut b = base;
    b[103936 + 57] |= 0x80;
    let f = Folder::new();
    let doc = open(&f.write("ext", &b), &budget(), None).unwrap();
    let bytes = read_entry(&doc, entry(&doc, "Sparse")).unwrap();
    assert!(bytes[..18432].iter().all(|&b| b == 0));
    assert_eq!(&bytes[18432..], b"tail");
}

#[test]
fn ext_rejects_journal_replay_links_encryption_and_privileged_nodes() {
    for (sample, at, byte, why) in [
        (EXT3, 1024 + 96, 4, "recovery"),
        (EXT2, 39936 + 1, 0x20, "link"),
        (EXT2, 39936 + 1, 0xa0, "special"),
        (EXT2, 39936 + 26, 3, "link"),
        (EXT2, 39936 + 33, 8, "encrypt"),
    ] {
        let mut b = image(sample);
        b[at] ^= byte;
        let f = Folder::new();
        match open(&f.write("volume", &b), &budget(), None) {
            Err(ArchiveError::Unsupported(s)) => {
                assert!(s.to_lowercase().contains(why), "{s}: wanted {why}")
            }
            Err(e) => panic!("{e}: expected unsupported {why}"),
            Ok(_) => panic!("accepted {why}"),
        }
    }
}
