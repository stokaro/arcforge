//! QEMU converts each image back to the same 8 MiB disk before packing it.
use super::filesystems::{JOURNAL, image};
use super::*;

const VDI: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/vdi-dynamic.img.gz");
const VDI_FIXED: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/vdi-fixed.img.gz");
const VHD: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/vhd-dynamic.img.gz");
const VHD_FIXED: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/vhd-fixed.img.gz");
const QCOW: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/qcow-v1.img.gz");
const V2: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/qcow2-v2.img.gz");
const V3: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/qcow2-v3.img.gz");

#[test]
fn short_empty_qcow_has_a_guest_but_no_allocated_clusters() {
    // qemu-img convert -f qcow reads all 8 MiB from this 80-byte file.
    let mut tiny = image(QCOW);
    tiny.truncate(48);
    tiny.resize(80, 0);
    let temp = Folder::new();
    let doc = open(&temp.write("empty", &tiny), &budget(), None).unwrap();
    let options = StreamLimits {
        max_read_bytes: 0,
        ..Default::default()
    };
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(&doc, &options, &cancel).unwrap();
    let mut bytes = Vec::new();
    stream.copy_entry(0, &mut bytes, &mut |_| {}).unwrap();
    assert_eq!(stream.finish().unwrap().bytes_read, 0);
    assert_eq!(bytes.len(), 8 << 20);
    assert!(bytes.iter().all(|n| *n == 0));
    refused(&tiny[..23], "header", false);
}

#[test]
fn a_guest_sector_can_contain_an_unrelated_cookie() {
    let mut data = image(VDI);
    let last = data.len() - 512;
    data[last..last + 8].copy_from_slice(b"conectix");
    let temp = Folder::new();
    let path = temp.write("raw", &data);
    let b = budget();
    assert!(detect_file(&path, &b).unwrap().find("vdi").is_ok());
    let doc = open(&path, &b, None).unwrap();
    let guest = read_entry(&doc, 0).unwrap();
    assert_eq!(&guest[guest.len() - 512..guest.len() - 504], b"conectix");
}

#[test]
fn qcow_tables_behind_the_end_of_the_disk_are_not_part_of_it() {
    let mut data = image(V3);
    data[36..40].copy_from_slice(&2u32.to_be_bytes());
    let temp = Folder::new();
    let doc = open(&temp.write("spare", &data), &budget(), None).unwrap();
    assert!(read_entry(&doc, 0).unwrap() == disk());
    // Older versions of QEMU kept the state of a machine there.
    data.copy_within(196608..196616, 196616);
    let doc = open(&temp.write("spare", &data), &budget(), None).unwrap();
    assert!(read_entry(&doc, 0).unwrap() == disk());
}

#[test]
fn qcow_malformed_backing_names_are_distinct_from_a_missing_parent() {
    for (offset, n) in [(128, 2000), (u64::MAX, 8), (8, 1)] {
        let mut data = image(V3);
        data[8..16].copy_from_slice(&u64::to_be_bytes(offset));
        data[16..20].copy_from_slice(&u32::to_be_bytes(n));
        refused(&data, "backing", false);
    }
}

#[test]
fn zero_filled_reads_charge_only_the_storage_they_touch() {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let temp = Folder::new();
    let doc = open(&temp.write("sparse", &image(VDI)), &budget(), None).unwrap();
    let table = nested(&doc, 0, &budget(), Some(0)).unwrap();
    for (start, max_read_bytes) in [(4 << 20, 0), (3 * 1024 * 1024 - 37, 37)] {
        let limits = TraversalLimits {
            max_read_bytes,
            ..Default::default()
        };
        let b = TraversalBudget::new(limits, &CancellationToken::new());
        let src = &table.origin.as_ref().unwrap().source;
        let mut cursor = SourceCursor::new(Arc::clone(src), &b);
        cursor.seek(SeekFrom::Start(start)).unwrap();
        let mut bytes = [1; 512];
        cursor.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, [0; 512]);
        assert_eq!(b.usage().read_bytes, max_read_bytes);
    }
}

#[test]
fn partition_preflight_and_stream_cost_exclude_unallocated_clusters() {
    let temp = Folder::new();
    let doc = open(&temp.write("pc", &image(V2)), &budget(), None).unwrap();
    let table = nested(&doc, 0, &budget(), Some(0)).unwrap();
    let id = entry(&table, "Partition 1.img");
    let options = StreamLimits {
        max_read_bytes: 4 * 4096,
        ..Default::default()
    };
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(&table, &options, &cancel).unwrap();
    stream.preflight_entries(&mut std::iter::once(id)).unwrap();
    let mut bytes = Vec::new();
    stream.copy_entry(id, &mut bytes, &mut |_| {}).unwrap();
    assert!(bytes == disk()[1 << 20..(1 << 20) + 2880 * 512]);
    assert_eq!(stream.finish().unwrap().bytes_read, options.max_read_bytes);
}

const VMDK: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/vmdk-sparse.img.gz");
const VHDX: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/vhdx-dynamic.img.gz");
const VHDX_FIXED: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/vhdx-fixed.img.gz");

#[test]
fn monolithic_sparse_vmware_image_reads_the_same_file() {
    verify(VMDK, "vmdk");
}

#[test]
fn vmdk_cross_checks_both_tables_and_needs_no_name() {
    let original = image(VMDK);
    let at = |s: &str| {
        original
            .windows(s.len())
            .position(|v| v == s.as_bytes())
            .unwrap()
    };
    let mut b = original.clone();
    b[at("parentCID=") + 10] = b'1';
    refused(&b, "parent", false);
    // The one extent is in the file itself, whatever name it had.
    let mut b = original.clone();
    let p = at("vmdk-sparse");
    b[p..p + 2].copy_from_slice(b"d/");
    b[72] = 1;
    let temp = Folder::new();
    let doc = open(&temp.write("renamed", &b), &budget(), None).unwrap();
    assert!(read_entry(&doc, 0).unwrap() == disk());
    assert!(doc.warnings.iter().any(|w| w.contains("not closed")));
    let mut b = original.clone();
    b[22 * 512] ^= 1;
    let doc = open(&temp.write("copies", &b), &budget(), None).unwrap();
    assert!(doc.warnings.iter().any(|w| w.contains("copies")));
    let mut b = original.clone();
    for slot in [22 * 512, 27 * 512] {
        b.copy_within(slot..slot + 4, slot + 64);
    }
    refused(&b, "overlap", false);
    let mut b = original;
    b[28..36].copy_from_slice(&u64::MAX.to_le_bytes());
    refused(&b, "descriptor", false);
}

#[test]
fn vhdx_dynamic_and_fixed_map_the_same_guest() {
    verify(VHDX, "vhdx");
    verify(VHDX_FIXED, "vhdx");
}

fn checksum_vhdx(b: &mut [u8]) {
    b[4..8].fill(0);
    let mut c = u32::MAX;
    for &byte in b.iter() {
        c ^= u32::from(byte);
        for _ in 0..8 {
            c = if c & 1 == 0 {
                c >> 1
            } else {
                (c >> 1) ^ 0x82f6_3b78
            };
        }
    }
    b[4..8].copy_from_slice(&(!c).to_le_bytes());
}

#[test]
fn vhdx_uses_the_current_checked_header_and_requires_a_clean_log() {
    let original = image(VHDX);
    let mut b = original.clone();
    b[65536 + 4] ^= 1;
    let temp = Folder::new();
    let doc = open(&temp.write("redundant", &b), &budget(), None).unwrap();
    assert!(read_entry(&doc, 0).unwrap() == disk());
    b[131072 + 4] ^= 1;
    refused(&b, "header", false);
    let mut b = original;
    let active = &mut b[131072..131072 + 4096];
    active[48] = 1;
    checksum_vhdx(active);
    refused(&b, "log", true);
}

#[test]
fn vhdx_checks_regions_metadata_and_bat_before_publishing_the_disk() {
    let mut b = image(VHDX);
    b[3 * 65536 + 4] ^= 1;
    b[4 * 65536 + 4] ^= 1;
    refused(&b, "region", false);
    b[3 * 65536 + 4] ^= 1;
    b[4 * 65536 + 4] ^= 1;
    b[(3 << 20) + 65536 + 4] = 2;
    refused(&b, "parent", true);
    b[(3 << 20) + 65536 + 4] = 0;
    b[(3 << 20) + 65568..(3 << 20) + 65572].fill(0);
    refused(&b, "sector", false);
    let mut b = image(VHDX);
    b.copy_within(2 << 20..(2 << 20) + 8, (2 << 20) + 8);
    refused(&b, "overlap", false);
    b[2 << 20] = 7;
    refused(&b, "block", false);
    let mut b = image(VHDX);
    b[2 << 20..(2 << 20) + 8].copy_from_slice(&((3u64 << 20) | 6).to_le_bytes());
    refused(&b, "overlap", false);
}

#[test]
fn vhdx_4kn_geometry_follows_the_logical_disk_into_the_partition_table() {
    let mut b = image(VHDX);
    let at = (3 << 20) + 65568;
    b[at..at + 4].copy_from_slice(&4096u32.to_le_bytes());
    b[at + 4..at + 8].copy_from_slice(&4096u32.to_le_bytes());
    let guest = (8 << 20) + 446;
    b[guest + 8..guest + 12].copy_from_slice(&256u32.to_le_bytes());
    b[guest + 12..guest + 16].copy_from_slice(&360u32.to_le_bytes());
    let t = Folder::new();
    let doc = open(&t.write("4kn", &b), &budget(), None).unwrap();
    let table = nested(&doc, 0, &budget(), Some(0)).unwrap();
    let part = entry(&table, "Partition 1.img");
    let bytes = read_entry(&table, part).unwrap();
    assert_eq!(bytes.len(), 360 * 4096);
    assert!(bytes == disk()[1 << 20..(1 << 20) + 360 * 4096]);
    let fat = nested(&table, part, &budget(), Some(0)).unwrap();
    assert_eq!(
        read_entry(&fat, entry(&fat, "Documents/Field notes.txt")).unwrap(),
        b"Blue notes.\n"
    );
}

#[test]
fn vmdk_quoted_filename_can_contain_an_equals_sign() {
    let mut b = image(VMDK);
    let at = b.windows(11).position(|s| s == b"vmdk-sparse").unwrap();
    b[at + 4] = b'=';
    let t = Folder::new();
    let doc = open(&t.write("label", &b), &budget(), None).unwrap();
    assert!(read_entry(&doc, 0).unwrap() == disk());
}

#[test]
fn vmdk_parent_identifier_must_be_hex() {
    let mut b = image(VMDK);
    let at = b.windows(8).position(|s| s == b"ffffffff").unwrap();
    b[at..at + 8].fill(b'z');
    refused(&b, "parent", false);
}

#[test]
fn vmdk_extent_must_match_the_header_sector_count() {
    let mut b = image(VMDK);
    let at = b.windows(5).position(|s| s == b"16384").unwrap();
    // A grain less. Inside the last grain the size can differ.
    b[at..at + 5].copy_from_slice(b"16256");
    refused(&b, "extent", false);
}

#[test]
fn a_malformed_known_vhdx_record_does_not_imply_a_new_feature() {
    let mut b = image(VHDX);
    let start = (3 << 20) + 32;
    b[start + 20..start + 24].copy_from_slice(&4u32.to_le_bytes());
    refused(&b, "metadata", false);
}

fn disk() -> Vec<u8> {
    let mut bytes = image(JOURNAL);
    bytes.resize((8 << 20) - 512, 0);
    bytes.extend((0u8..=255).cycle().take(512));
    bytes
}

fn verify(input: &[u8], kind: &str) {
    let temp = Folder::new();
    let data = image(input);
    let path = temp.write("unknown", &data);
    let limits = TraversalLimits {
        max_temp_bytes: 0,
        ..Default::default()
    };
    let b = TraversalBudget::new(limits, &CancellationToken::new());
    let detection = detect_file(&path, &b).unwrap();
    assert!(
        detection.find(kind).is_ok(),
        "{kind} missing from {detection:?}"
    );
    let doc = open(&path, &b, None).unwrap();
    assert_eq!(doc.capabilities().format.id, kind);
    assert!(!doc.capabilities().format.write);
    let id = entry(&doc, "Logical disk.img");
    let expected = disk();
    assert_eq!(
        doc.entry(id).unwrap().container.size,
        Some(expected.len() as u64)
    );
    let exported = read_entry(&doc, id).unwrap();
    assert!(exported == expected, "{kind} exported different disk bytes");
    let table = nested(&doc, id, &b, Some(0)).unwrap();
    assert_eq!(table.capabilities().format.id, "mbr");
    let origin = &table.origin.as_ref().unwrap().source;
    let mut cursor = SourceCursor::new(Arc::clone(origin), &b);
    use std::io::{Read as _, Seek as _, SeekFrom};
    for start in [
        0,
        511,
        4094,
        65535,
        (1 << 20) - 17,
        (3 << 20) - 113,
        (7 << 20) - 400,
        expected.len() - 64,
    ] {
        cursor.seek(SeekFrom::Start(start as u64)).unwrap();
        let mut bytes = [0; 1536];
        let n = bytes.len().min(expected.len() - start);
        cursor.read_exact(&mut bytes[..n]).unwrap();
        assert_eq!(
            &bytes[..n],
            &expected[start..start + n],
            "{kind} at {start}"
        );
    }
    let partition = entry(&table, "Partition 1.img");
    let volume = nested(&table, partition, &b, Some(0)).unwrap();
    drop(table);
    drop(doc);
    assert_eq!(volume.capabilities().format.id, "fat");
    let note = entry(&volume, "Documents/Field notes.txt");
    assert_eq!(read_entry(&volume, note).unwrap(), b"Blue notes.\n");
    assert!(b.usage().read_bytes < (1 << 20));
    assert_eq!(b.usage().temp_bytes, 0);
    assert!(fs::read(&path).unwrap() == data);
    replace(&path, &data);
    assert!(matches!(
        read_entry(&volume, note),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn vdi_dynamic_and_static_reach_the_fat_file_without_a_copy() {
    for x in [VDI, VDI_FIXED] {
        verify(x, "vdi")
    }
}

#[test]
fn a_fixed_vhd_footer_wins_over_the_ext_superblock_in_its_guest() {
    let mut disk = image(VHD_FIXED);
    let fs = image(include_bytes!(
        "../../../../../../tests/fixtures/disk/ext4-1024.img.gz"
    ));
    assert_eq!(disk.len(), fs.len() + 512);
    disk[..fs.len()].copy_from_slice(&fs);
    let temp = Folder::new();
    let path = temp.write("unknown", &disk);
    let b = budget();
    assert!(detect_file(&path, &b).unwrap().find("vhd").is_ok());
    let doc = open(&path, &b, None).unwrap();
    assert_eq!(doc.capabilities().format.id, "vhd");
    let volume = nested(&doc, entry(&doc, "Logical disk.img"), &b, Some(0)).unwrap();
    assert_eq!(volume.capabilities().format.id, "ext4");
    let note = entry(&volume, "Cards/Field notes.txt");
    assert_eq!(read_entry(&volume, note).unwrap(), b"Blue notes.\n");
}

#[test]
fn vhd_footer_wins_over_the_guest_mbr_and_dynamic_blocks_respect_holes() {
    for x in [VHD_FIXED, VHD] {
        verify(x, "vhd")
    }
}

#[test]
fn qcow_versions_have_independent_guest_byte_checks() {
    verify(QCOW, "qcow");
    for x in [V2, V3] {
        verify(x, "qcow2")
    }
}

fn refused(data: &[u8], message: &str, unsupported: bool) {
    let t = Folder::new();
    let path = t.write("disk", data);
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
    assert!(fs::read(path).unwrap() == data);
}

#[test]
fn vdi_duplicate_out_of_bounds_and_missing_parent_are_distinct() {
    let original = image(VDI);
    for (at, value, why, unsupported) in [
        (516, 0, "overlap", false),
        (512, 10, "block", false),
        (376, 0, "block", false),
        (424, 3, "parent", true),
        (76, 4, "parent", true),
        (340, 0, "table", false),
    ] {
        let mut b = original.clone();
        b[at..at + 4].copy_from_slice(&u32::to_le_bytes(value));
        refused(&b, why, unsupported);
    }
    refused(&original[..original.len() - 1], "range", false);
}

#[test]
fn vhd_validates_both_footers_header_and_all_allocated_ranges() {
    let original = image(VHD);
    for (at, why) in [
        (24, "footer"),
        (original.len() - 512 + 24, "footer"),
        (512 + 77, "header"),
    ] {
        let mut b = original.clone();
        b[at] ^= 1;
        refused(&b, why, false);
    }
    let mut b = original;
    b.copy_within(1536..1540, 1540);
    refused(&b, "overlap", false);
}

#[test]
fn qcow_names_a_missing_backing_file_and_refuses_cross_links() {
    for sample in [QCOW, V2, V3] {
        let mut b = image(sample);
        b[8..16].copy_from_slice(&2048u64.to_be_bytes());
        b[16..20].copy_from_slice(&8u32.to_be_bytes());
        b[2048..2056].copy_from_slice(b"prev.img");
        let temp = Folder::new();
        assert!(matches!(
            open(&temp.write("disk", &b), &budget(), None),
            Err(ArchiveError::MissingSidecar { reference, .. }) if reference == "prev.img"
        ));
    }
    let mut b = image(V2);
    b.copy_within(16384..16392, 16392);
    refused(&b, "overlap", false);
    // Reference counts are for programs that write.
    let mut b = image(V3);
    b[131072 + 8..131072 + 10].fill(0);
    let temp = Folder::new();
    let doc = open(&temp.write("counts", &b), &budget(), None).unwrap();
    assert!(read_entry(&doc, 0).unwrap() == disk());
    assert!(doc.warnings.iter().any(|w| w.contains("reference counts")));
    let mut b = image(V2);
    b[40..48].copy_from_slice(&u64::MAX.to_be_bytes());
    refused(&b, "table", false);
}

#[test]
fn holes_consume_output_and_cancel_stops_export() {
    let f = Folder::new();
    let doc = open(&f.write("disk", &image(VDI)), &budget(), None).unwrap();
    let cancel = CancellationToken::new();
    let limits = StreamLimits {
        max_total_bytes: (8 << 20) - 1,
        ..Default::default()
    };
    let mut stream = begin_stream(&doc, &limits, &cancel).unwrap();
    let mut out = Vec::new();
    assert!(matches!(
        stream.copy_entry(0, &mut out, &mut |_| {}),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert!(out.is_empty());
    let mut stream = begin_stream(&doc, &StreamLimits::default(), &cancel).unwrap();
    assert!(matches!(
        stream.copy_entry(0, &mut out, &mut |p| if p.entry_bytes_written >= 4 << 20 {
            cancel.cancel()
        }),
        Err(ArchiveError::Cancelled)
    ));
    assert!(out.len() >= 4 << 20 && out.len() < 8 << 20);
}
