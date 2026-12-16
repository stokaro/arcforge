//! File systems created and read back with Linux tools, without mounts.
use super::*;
use crate::archive::{EntryKind, ExtractionLimits, ExtractionSelection, plan_extraction};
use sha2::{Digest, Sha256};

const LE: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/little.cramfs");
const BE: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/big.cramfs");
const CR_LINK: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/special.cramfs");

fn check_volume(data: &[u8], kind: &str) {
    let f = Folder::new();
    let path = f.write("files", data);
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, kind);
    assert!(!doc.capabilities().format.write);
    assert_eq!(doc.entries.len(), 5);
    assert!(doc.entry(entry(&doc, "Notes")).unwrap().is_directory);
    assert_eq!(
        read_entry(&doc, entry(&doc, "Guide.txt")).unwrap(),
        b"Read the field notes.\n"
    );
    assert_eq!(
        read_entry(&doc, entry(&doc, "Notes/Blue.txt")).unwrap(),
        b"Blue notes.\n"
    );
    assert!(
        read_entry(&doc, entry(&doc, "Notes/Empty"))
            .unwrap()
            .is_empty()
    );
    let id = entry(&doc, "Notes/Samples.bin");
    let bytes = read_entry(&doc, id).unwrap();
    assert_eq!(bytes.len(), 12_299);
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        "4bb853718f9e70d653b125c34d8d4bea978ba6d2f324d3d34f64442da552c9a6"
    );
    assert_eq!(doc.entry(id).unwrap().unix_mode, Some(0o100644));
    assert_eq!(doc.entry(id).unwrap().posix_permissions, None);
    assert_eq!(fs::read(&path).unwrap(), data);
    replace(&path, data);
    assert!(matches!(
        read_entry(&doc, id),
        Err(ArchiveError::SourceChanged)
    ));
}

fn check_special(data: &[u8]) {
    let f = Folder::new();
    let doc = open(&f.write("special", data), &budget(), None).unwrap();
    let pipe = entry(&doc, "Queue");
    assert_eq!(doc.entry(pipe).unwrap().kind, EntryKind::Special);
    let link = entry(&doc, "Readme");
    assert_eq!(doc.entry(link).unwrap().kind, EntryKind::Symlink);
    assert_eq!(read_entry(&doc, link).unwrap(), b"Guide.txt");
    let p = plan_extraction(
        &doc,
        &ExtractionSelection::All,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(p.skipped.len(), 1);
    assert_eq!(p.skipped[0].entry_id, Some(pipe));
    assert!(
        p.entries
            .iter()
            .any(|e| e.entry_id == link && e.kind == EntryKind::Symlink)
    );
}

fn check_partition(data: &[u8]) {
    let f = Folder::new();
    let mut disk = vec![0u8; 512];
    disk[510..].copy_from_slice(&[0x55, 0xaa]);
    disk[450] = 0x83;
    disk[454..458].copy_from_slice(&1u32.to_le_bytes());
    disk[458..462].copy_from_slice(&((data.len() / 512) as u32).to_le_bytes());
    disk.extend_from_slice(data);
    disk.extend_from_slice(&[0xaa; 512]);
    let b = TraversalBudget::new(
        TraversalLimits {
            max_temp_bytes: 0,
            ..Default::default()
        },
        &CancellationToken::new(),
    );
    let table = open(&f.write("disk", &disk), &b, None).unwrap();
    let doc = nested(&table, 0, &b, Some(0)).unwrap();
    assert_eq!(
        read_entry(&doc, entry(&doc, "Notes/Blue.txt")).unwrap(),
        b"Blue notes.\n"
    );
    assert_eq!(b.usage().temp_bytes, 0);
}

#[test]
fn cramfs_reads_both_byte_orders_in_a_file_and_in_a_partition() {
    for data in [LE, BE] {
        check_volume(data, "cramfs");
        check_partition(data);
    }
}

#[test]
fn cramfs_leaves_the_queue_out_and_uses_the_link_policy() {
    check_special(CR_LINK);
}

fn crc(data: &mut [u8]) {
    data[32..36].fill(0);
    let sum = crc32fast::hash(data);
    data[32..36].copy_from_slice(&sum.to_le_bytes());
}

#[test]
fn cramfs_checks_crc_directory_loops_and_block_pointers() {
    let mut corrupt = LE.to_vec();
    corrupt[217] ^= 1;
    invalid(&corrupt, "checksum");
    for (at, bits, reason) in [
        (108, ((76 / 4) << 6) | 2, "directory"),
        (108, ((116 / 4) << 6) | 2, "directory"),
        (244, 249, "block"),
        (248, 292, "block"),
        (256, 9000, "block"),
        (128, ((184 / 4) << 6) | 2, "overlap"),
        (44, u32::MAX, "count"),
    ] {
        let mut bad = LE.to_vec();
        bad[at..at + 4].copy_from_slice(&bits.to_le_bytes());
        crc(&mut bad);
        invalid(&bad, reason);
    }
    let mut bad = LE.to_vec();
    bad[217] ^= 1;
    crc(&mut bad);
    let f = Folder::new();
    let doc = open(&f.write("image", &bad), &budget(), None).unwrap();
    assert!(read_entry(&doc, entry(&doc, "Guide.txt")).is_err());
    assert_eq!(
        read_entry(&doc, entry(&doc, "Notes/Blue.txt")).unwrap(),
        b"Blue notes.\n"
    );
}

#[test]
fn reading_one_cramfs_file_charges_only_its_blocks_and_obeys_cancellation() {
    let f = Folder::new();
    let doc = open(&f.write("image", LE), &budget(), None).unwrap();
    let id = entry(&doc, "Notes/Samples.bin");
    let mut limits = StreamLimits {
        max_read_bytes: 4446 - 260,
        ..Default::default()
    };
    let c = CancellationToken::new();
    let mut s = begin_stream(&doc, &limits, &c).unwrap();
    let mut out = Vec::new();
    s.copy_entry(id, &mut out, &mut |_| {}).unwrap();
    assert_eq!(s.finish().unwrap().bytes_read, 4446 - 260);
    let mut s = begin_stream(&doc, &limits, &c).unwrap();
    out.clear();
    assert!(matches!(
        s.copy_entry(id, &mut out, &mut |_| c.cancel()),
        Err(ArchiveError::Cancelled)
    ));
    assert_eq!(out.len(), 4096);
    let c = CancellationToken::new();
    limits.max_read_bytes -= 1;
    let mut s = begin_stream(&doc, &limits, &c).unwrap();
    out.clear();
    assert!(matches!(
        s.copy_entry(id, &mut out, &mut |_| {}),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert!(out.is_empty());
}
