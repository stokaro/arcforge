//! The reference reader is DiskImages, with a sector-for-sector round trip.
use super::filesystems::{JOURNAL, image};
use super::*;

const UDRO: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/udro.dmg");
const UDZO: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/udzo.dmg");
const UDBZ: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/udbz.dmg");
const ULFO: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/ulfo.dmg");
const ULMO: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/ulmo.dmg");
/// What `hdiutil create -srcfolder` writes on macOS 27: a GUID partition
/// map with one APFS (LZFSE) or HFS+ (zlib) partition.
const APFS_DMG: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/apfs.dmg");
const HFS_DMG: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/hfsplus.dmg");
const RUN_BYTES: u64 = 40 * 512;

#[test]
fn a_bad_chunk_checksum_spends_the_decoded_bytes_even_when_no_copy_survives() {
    let t = Folder::new();
    let mut damaged = UDZO.to_vec();
    // The first zlib member is 39 bytes and describes the MBR.
    damaged[38] ^= 1;
    let doc = open(&t.write("disk", &damaged), &budget(), None).unwrap();
    let b = TraversalBudget::new(
        TraversalLimits {
            max_decoded_bytes: RUN_BYTES,
            ..Default::default()
        },
        &CancellationToken::new(),
    );
    assert!(nested(&doc, 0, &b, None).is_err());
    assert_eq!(b.usage().temp_bytes, 0);
    assert_eq!(b.usage().decoded_bytes, 512);
    assert!(matches!(
        nested(&doc, 0, &b, None),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(b.usage().decoded_bytes, 512);
}

#[test]
fn the_codec_id_matches_the_backend_used_for_zlib_chunks() {
    let t = Folder::new();
    let doc = open(&t.write("disk", UDZO), &budget(), None).unwrap();
    let caps = &doc.capabilities().format;
    assert!(caps.extraction_compression.iter().any(|id| id == "deflate"));
    assert_eq!(caps.preview_compression, caps.extraction_compression);
}

#[test]
fn resource_keys_include_leading_and_trailing_spaces() {
    let mut data = UDZO.to_vec();
    let at = data.windows(4).position(|w| w == b"blkx").unwrap();
    // Borrow one byte of indentation on either side of the key.
    let open = at - 5;
    data[open - 1..at + 11].copy_from_slice(b"<key> blkx </key>");
    rejected(&data, "resource", false);
}

// Change just one byte of an independently generated mish record, keeping
// the size and line breaks of the plist and all other data unchanged.
fn change_map(index: usize, offset: usize, value: u8) -> Vec<u8> {
    change_map_in(UDZO, index, offset, value)
}

fn change_map_in(image: &[u8], index: usize, offset: usize, value: u8) -> Vec<u8> {
    let mut data = image.to_vec();
    let at = data
        .windows(6)
        .enumerate()
        .filter(|(_, w)| *w == b"bWlzaA")
        .nth(index)
        .unwrap()
        .0;
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let positions = data[at..]
        .iter()
        .enumerate()
        .filter(|(_, b)| !b.is_ascii_whitespace())
        .skip(offset / 3 * 4)
        .take(4)
        .map(|(i, _)| i + at)
        .collect::<Vec<_>>();
    let mut word = 0u32;
    for &pos in &positions {
        word = (word << 6) | alphabet.iter().position(|&b| b == data[pos]).unwrap() as u32;
    }
    let shift = 16 - (offset % 3) * 8;
    word = (word & !(255 << shift)) | ((value as u32) << shift);
    for (i, pos) in positions.into_iter().enumerate() {
        data[pos] = alphabet[((word >> (18 - 6 * i)) & 63) as usize];
    }
    data
}

#[test]
fn bad_chunk_descriptors_fail_while_indexing_the_maps() {
    for (table, at, value, why) in [
        (0, 203, 3, "length"),
        (0, 16, 255, "overflow"),
        (0, 204 + 15, 1, "chunk range"),
        (0, 204 + 23, 2, "chunk range"),
        (0, 204 + 31, 1, "data fork"),
        (1, 15, 0, "overlap"),
        (1, 204 + 39, 1, "skipped"),
        (2, 204 + 32, 1, "chunk"),
    ] {
        rejected(&change_map(table, at, value), why, false);
    }
    rejected(&change_map(0, 204 + 3, 9), "chunk type", true);
}

#[test]
fn five_dmg_encodings_produce_the_same_logical_disk_without_copying_free_space() {
    let mut disk = image(JOURNAL);
    disk.truncate(4928 * 512);
    for input in [UDRO, UDZO, UDBZ, ULFO, ULMO] {
        let t = Folder::new();
        let path = t.write("disk", input);
        let b = TraversalBudget::new(
            TraversalLimits {
                max_temp_bytes: RUN_BYTES,
                max_decoded_bytes: RUN_BYTES,
                ..Default::default()
            },
            &CancellationToken::new(),
        );
        let choices = detect_file(&path, &b).unwrap();
        assert_eq!(
            choices
                .interpretations
                .iter()
                .map(|i| i.format.as_str())
                .collect::<Vec<_>>(),
            ["dmg", "raw-disk"]
        );
        let doc = open(&path, &b, None).unwrap();
        assert_eq!(doc.capabilities().format.id, "dmg");
        assert!(!doc.capabilities().format.write);
        assert_eq!(b.usage().temp_bytes, 0);
        let id = entry(&doc, "Logical disk.img");
        assert!(read_entry(&doc, id).unwrap() == disk);
        let table = nested(&doc, id, &b, Some(RUN_BYTES)).unwrap();
        assert_eq!(table.capabilities().format.id, "mbr");
        let guest = nested(&table, entry(&table, "Partition 1.img"), &b, Some(0)).unwrap();
        drop(table);
        drop(doc);
        let id = entry(&guest, "Documents/Field notes.txt");
        assert_eq!(read_entry(&guest, id).unwrap(), b"Blue notes.\n");
        assert_eq!(b.usage().temp_bytes, RUN_BYTES);
        assert_eq!(b.usage().decoded_bytes, RUN_BYTES);
        assert!(fs::read(&path).unwrap() == input);
        replace(&path, input);
        assert!(matches!(
            read_entry(&guest, id),
            Err(ArchiveError::SourceChanged)
        ));
        drop(guest);
        assert_eq!(b.usage().temp_bytes, 0);
    }
}

fn rejected(bytes: &[u8], why: &str, unsupported: bool) {
    let t = Folder::new();
    let path = t.write("untitled", bytes);
    let why_found = match open(&path, &budget(), None) {
        Err(ArchiveError::Unsupported(e)) if unsupported => e,
        Err(ArchiveError::InvalidArchive(e)) if !unsupported => e,
        Err(other) => panic!("wanted {why}, got {other}"),
        Ok(_) => panic!("accepted {why}"),
    };
    assert!(
        why_found.to_lowercase().contains(why),
        "wanted {why}, got {why_found}"
    );
    assert!(fs::read(&path).unwrap() == bytes);
}

#[test]
fn trailer_bounds_checksums_and_plist_structure_precede_data_reads() {
    for (field, reason) in [
        (32, "fork"),
        (216, "resource"),
        (224, "resource"),
        (492, "size"),
    ] {
        let mut data = UDZO.to_vec();
        let at = data.len() - 512 + field;
        data[at..at + 8].fill(0xff);
        rejected(&data, reason, false);
    }
    let mut data = UDRO.to_vec();
    data[UDRO.len() - 512 + 360] ^= 1;
    rejected(&data, "checksum", false);
    for bad in [b"oops", b"plst"] {
        let mut data = UDZO.to_vec();
        let at = data.windows(4).position(|w| w == b"blkx").unwrap();
        data[at..at + 4].copy_from_slice(bad);
        rejected(&data, "resource", false);
    }
}

#[test]
fn supported_dmg_does_not_consume_a_raw_mbr_or_accept_a_damaged_payload() {
    let t = Folder::new();
    let path = t.write("disk", UDRO);
    let b = budget();
    let detection = detect_file(&path, &b).unwrap();
    assert!(detection.find("dmg").is_ok());
    let raw = open(&path, &b, Some("raw-disk")).unwrap();
    assert!(read_entry(&raw, 0).unwrap() == UDRO);
    for input in [UDRO, UDZO, UDBZ, ULFO, ULMO] {
        let mut bytes = input.to_vec();
        bytes[16] ^= 128;
        let path = t.write("bad", &bytes);
        let doc = open(&path, &b, None).unwrap();
        assert!(read_entry(&doc, 0).is_err());
        assert!(nested(&doc, 0, &b, None).is_err());
        assert_eq!(b.usage().temp_bytes, 0);
    }
}

/// These images number their one segment 0 of 0, keep no checksum of the
/// whole data fork, store chunks out of order and mark zero runs, which
/// the block checksum covers.
#[test]
fn dmgs_that_hdiutil_creates_from_a_folder_open_down_to_their_files() {
    for (image, format) in [(APFS_DMG, "apfs"), (HFS_DMG, "hfsplus")] {
        let t = Folder::new();
        let doc = open(&t.write("Kit.dmg", image), &budget(), None).unwrap();
        assert_eq!(doc.capabilities().format.id, "dmg");
        let disk = nested(&doc, 0, &budget(), None).unwrap();
        assert_eq!(disk.capabilities().format.id, "gpt");
        let volume = nested(&disk, 0, &budget(), None).unwrap();
        assert_eq!(volume.capabilities().format.id, format);
        let guide = entry(&volume, "Guide.txt");
        assert_eq!(read_entry(&volume, guide).unwrap(), b"Blue notes.\n");
    }
    // The backup GPT header's chunk moved into the backup table's.
    rejected(
        &change_map_in(APFS_DMG, 7, 204 + 31, 0xf0),
        "overlap",
        false,
    );
    // A zero run read as free sectors leaves the block checksum short.
    let t = Folder::new();
    let free = change_map_in(HFS_DMG, 4, 204 + 40 + 3, 2);
    let doc = open(&t.write("Kit.dmg", &free), &budget(), None).unwrap();
    match nested(&doc, 0, &budget(), None) {
        Err(ArchiveError::InvalidArchive(e)) => assert!(e.contains("block checksum"), "{e}"),
        other => panic!("{:?}", other.map(|d| d.entries.len())),
    }
}

#[test]
fn segment_requests_and_encryption_never_fall_back_to_the_guest() {
    let mut data = UDZO.to_vec();
    data[UDZO.len() - 512 + 63] = 2;
    rejected(&data, "segment", true);
    let mut bytes = vec![0; 1536];
    bytes[..8].copy_from_slice(b"encrcdsa");
    rejected(&bytes, "encrypt", true);
}

#[test]
fn opening_a_dmg_partition_shares_each_limit_and_releases_a_failed_copy() {
    let t = Folder::new();
    let doc = open(&t.write("disk", UDZO), &budget(), None).unwrap();
    for limits in [
        TraversalLimits {
            max_temp_bytes: RUN_BYTES - 1,
            ..Default::default()
        },
        TraversalLimits {
            max_decoded_bytes: RUN_BYTES - 1,
            ..Default::default()
        },
        TraversalLimits {
            max_memory_bytes: 128,
            ..Default::default()
        },
        TraversalLimits {
            max_read_bytes: 300,
            ..Default::default()
        },
    ] {
        let b = TraversalBudget::new(limits, &CancellationToken::new());
        assert!(matches!(
            nested(&doc, 0, &b, None),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert_eq!(b.usage().temp_bytes, 0);
        assert_eq!(b.usage().memory_bytes, 0);
    }
    let cancel = CancellationToken::new();
    let mut bytes = Vec::new();
    let mut stream = begin_stream(&doc, &StreamLimits::default(), &cancel).unwrap();
    let result = stream.copy_entry(0, &mut bytes, &mut |_| cancel.cancel());
    assert!(matches!(result, Err(ArchiveError::Cancelled)));
    assert!(bytes.len() <= 32768);
}
