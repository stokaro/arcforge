use super::*;

const IMAGE: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/ntfs.img.gz");
const MFT: usize = 4 * 4096;
const SMALL: usize = MFT + 64 * 1024;
const LARGE: usize = MFT + 65 * 1024;
const FILE_DATA: usize = LARGE + 344;
const INDEX: usize = 261 * 4096;
const BITMAP: usize = 263 * 4096;

fn palette() -> Vec<u8> {
    (0u8..=255).cycle().take(12544).collect()
}

#[test]
fn reads_resident_and_nonresident_ntfs_files_by_live_index_reference() {
    let dir = Folder::new();
    let file = dir.write("volume", &image(IMAGE));
    let doc = open(&file, &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "ntfs");
    assert_eq!(doc.entries.len(), 2);
    let note = entry(&doc, "Field notes.txt");
    assert_eq!(
        doc.entry(note).unwrap().modified_time.utc_seconds,
        Some(1768566600)
    );
    assert_eq!(read_entry(&doc, note).unwrap(), b"Blue notes.\n");
    assert_eq!(
        read_entry(&doc, entry(&doc, "Palette.bin")).unwrap(),
        palette()
    );
    assert!(!doc.capabilities().format.write);
    let mut disk = image(IMAGE);
    disk[SMALL + 376] = b'G';
    replace(&file, &disk);
    assert!(matches!(
        read_entry(&doc, note),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn ntfs_refuses_incomplete_records_invalid_maps_and_stale_directory_references() {
    let original = image(IMAGE);
    invalid(&original[..original.len() - 1], "range");
    for (offset, change, message) in [
        (SMALL + 510, 1, "update sequence"),
        (INDEX + 1022, 1, "update sequence"),
        (LARGE + 44, 1, "record number"),
        (SMALL + 356, 40, "attribute length"),
        (MFT + 256 + 66, 2, "mft"),
        (FILE_DATA + 65, 1, "run"),
        (FILE_DATA + 64, 0xd1, "run"),
        (FILE_DATA + 56, 1, "initialized"),
        (BITMAP + 361 / 8, 2, "unallocated"),
        (8192 + 8, 1, "reference"),
        (INDEX + 1240 + 6, 1, "reference"),
        (INDEX + 1240 + 82, 1, "name"),
        (INDEX + 1240 + 8, 112, "index entry"),
        (INDEX + 24 + 4, 0x80, "index"),
        (SMALL + 128 + 24, 1, "parent"),
        (SMALL + 20, 48, "attribute"),
    ] {
        let mut b = original.clone();
        b[offset] ^= change;
        invalid(&b, message);
    }
    let mut b = original;
    b[FILE_DATA + 66..FILE_DATA + 68].copy_from_slice(&4u16.to_le_bytes());
    invalid(&b, "overlap");
}

#[test]
fn ntfs_has_no_implicit_stream_link_or_reparse_fallback() {
    let original = image(IMAGE);
    for (offset, value, reason) in [
        (LARGE + 18, 2, "link"),
        (LARGE + 113, 4, "reparse"),
        (FILE_DATA + 12, 1, "compress"),
        (FILE_DATA + 13, 64, "encrypt"),
        (LARGE + 240, 32, "attribute list"),
        (SMALL + 352 + 9, 1, "stream"),
    ] {
        let f = Folder::new();
        let mut b = original.clone();
        if offset == SMALL + 352 + 9 {
            // Keep both a valid two-byte name and a valid resident value.
            b[SMALL + 356..SMALL + 360].copy_from_slice(&48u32.to_le_bytes());
            b[SMALL + 376..SMALL + 378].copy_from_slice(&[b'a', 0]);
            b[SMALL + 384..SMALL + 396].copy_from_slice(b"Blue notes.\n");
            b[SMALL + 400..SMALL + 404].fill(0xff);
            b[SMALL + 362] = 24;
            b[SMALL + 372] = 32;
            b[SMALL + 24..SMALL + 28].copy_from_slice(&408u32.to_le_bytes());
        }
        b[offset] = value;
        match open(&f.write("volume", &b), &budget(), None) {
            Err(ArchiveError::Unsupported(s)) => {
                assert!(s.to_lowercase().contains(reason), "{s}: expected {reason}")
            }
            Err(e) => panic!("{e}: expected unsupported {reason}"),
            Ok(_) => panic!("unexpected {reason}"),
        }
    }
}

#[test]
fn empty_nonresident_ntfs_data_has_no_last_cluster() {
    let mut b = image(IMAGE);
    let a = &mut b[FILE_DATA..FILE_DATA + 72];
    a[24..32].fill(0xff);
    a[40..].fill(0);
    for id in 361..365 {
        b[BITMAP + id / 8] &= !(1 << (id % 8));
    }
    let dir = Folder::new();
    let doc = open(&dir.write("empty", &b), &budget(), None).unwrap();
    assert!(
        read_entry(&doc, entry(&doc, "Palette.bin"))
            .unwrap()
            .is_empty()
    );
    b[FILE_DATA + 24] = 0;
    invalid(&b, "coverage");
}

#[test]
fn the_ntfs_master_table_mirror_must_be_at_the_recorded_cluster() {
    let mut b = image(IMAGE);
    let backup = b.len() - 512;
    for start in [0, backup] {
        b[start + 56..start + 64].copy_from_slice(&361_u64.to_le_bytes());
    }
    invalid(&b, "mirror");
}

#[test]
fn hidden_ntfs_system_references_still_match_their_live_records() {
    for (offset, why) in [(6, "reference"), (84, "name")] {
        let mut b = image(IMAGE);
        b[INDEX + 664 + offset] ^= 1;
        invalid(&b, why);
    }
}

#[test]
fn ntfs_counts_sparse_ranges_and_uninitialized_tail_as_output_not_input() {
    let f = Folder::new();
    let mut b = image(IMAGE);
    let a = &mut b[FILE_DATA..FILE_DATA + 96];
    a[4] = 88;
    a[13] = 0x80;
    a[32] = 72;
    a[34] = 4;
    a[56..64].copy_from_slice(&12400u64.to_le_bytes());
    a[64..72].copy_from_slice(&12288u64.to_le_bytes());
    a[72..88].fill(0);
    a[72..82].copy_from_slice(&[0x21, 2, 0x69, 1, 1, 1, 0x11, 1, 3, 0]);
    a[88..92].fill(0xff);
    b[LARGE + 24..LARGE + 28].copy_from_slice(&440u32.to_le_bytes());
    b[LARGE + 113] = 2;
    b[BITMAP + 363 / 8] &= !(1 << 3);
    let file = f.write("volume", &b);
    let doc = open(&file, &budget(), None).unwrap();
    let id = entry(&doc, "Palette.bin");
    let mut expected = palette();
    expected[8192..12288].fill(0);
    expected[12400..].fill(0);
    assert_eq!(read_entry(&doc, id).unwrap(), expected);
    let cancel = CancellationToken::new();
    let limits = StreamLimits {
        max_read_bytes: 8304,
        ..Default::default()
    };
    let mut reader = begin_stream(&doc, &limits, &cancel).unwrap();
    let mut data = Vec::new();
    reader.copy_entry(id, &mut data, &mut |_| {}).unwrap();
    let totals = reader.finish().unwrap();
    assert_eq!(totals.bytes_written, 12544);
    assert_eq!(totals.bytes_read, 8304);
    let limits = StreamLimits {
        max_total_bytes: 12543,
        ..Default::default()
    };
    let mut reader = begin_stream(&doc, &limits, &cancel).unwrap();
    data.clear();
    assert!(matches!(
        reader.copy_entry(id, &mut data, &mut |_| {}),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert!(data.is_empty());
}
