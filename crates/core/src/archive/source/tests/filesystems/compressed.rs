//! File systems created and read back with Linux tools, without mounts.
use super::*;
use crate::archive::{EntryKind, ExtractionLimits, ExtractionSelection, plan_extraction};
use sha2::{Digest, Sha256};

const LE: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/little.cramfs");
const BE: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/big.cramfs");
const CR_LINK: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/special.cramfs");

const SQ: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/fragment.sqfs");
const UNPACKED: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/stored.sqfs");
const LONG: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/directory.sqfs");
const SQ_LINK: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/links.sqfs");

#[test]
fn squashfs_handles_shared_tails_stored_blocks_and_sparse_pages() {
    let exported = include_bytes!("../../../../../../../tests/fixtures/disk/export.sqfs");
    for data in [SQ, UNPACKED, exported.as_slice()] {
        check_volume(data, "squashfs");
        check_partition(data);
    }
    check_special(SQ_LINK);
}

#[test]
fn squashfs_indexes_long_directories_and_accounts_for_the_shared_fragment() {
    let f = Folder::new();
    let doc = open(&f.write("directory", LONG), &budget(), None).unwrap();
    assert_eq!(doc.entries.len(), 361);
    let id = entry(&doc, "Page number 0001.txt");
    let other = entry(&doc, "Also page 1");
    assert_ne!(id, other);
    assert_eq!(read_entry(&doc, other).unwrap(), b"Page 1\n");
    assert_eq!(
        read_entry(&doc, entry(&doc, "Page number 0359.txt")).unwrap(),
        b"Page 359\n"
    );
    assert_eq!(doc.entry(id).unwrap().container.packed_size, None);
    assert_eq!(
        doc.entry(id).unwrap().modified_time.utc_seconds,
        Some(1735689600)
    );
    let expected = (0..360)
        .map(|i| format!("Page {i}\n").len() as u64)
        .sum::<u64>();
    let c = CancellationToken::new();
    let mut limits = StreamLimits {
        max_entry_bytes: 7,
        max_total_bytes: expected,
        ..Default::default()
    };
    let mut stream = begin_stream(&doc, &limits, &c).unwrap();
    let mut progress = 0;
    let mut bytes = Vec::new();
    stream
        .copy_entry(id, &mut bytes, &mut |event| {
            progress = event.bytes_discarded
        })
        .unwrap();
    assert_eq!(bytes, b"Page 1\n");
    assert_eq!(progress, expected - 7);
    assert_eq!(stream.totals().bytes_read, 720);
    assert_eq!(stream.totals().bytes_discarded, expected - 7);
    assert!(matches!(
        stream.copy_entry(other, &mut Vec::new(), &mut |_| {}),
        Err(ArchiveError::LimitExceeded(_))
    ));
    limits.max_total_bytes -= 1;
    let mut stream = begin_stream(&doc, &limits, &c).unwrap();
    assert!(matches!(
        stream.copy_entry(other, &mut Vec::new(), &mut |_| {}),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(stream.totals().bytes_read, 0);
}

#[test]
fn squashfs_rejects_bad_inode_offsets_loops_and_invalid_directory_sizes() {
    // Stored image with a 216-byte inode table and two directory records.
    let inode = 8333 + 2;
    let root_dir = 8551 + 2 + 60;
    for (at, value) in [
        (32, 185u64),          // root points inside an inode
        (64, 8552),            // inode table spans two sections
        (inode + 16, 8332),    // file crosses into metadata
        (inode + 20, 0),       // nonexistent fragment
        (inode + 28, 21),      // stored block longer than file
        (inode + 184 + 24, 0), // directory length below three
        (root_dir + 4, 999),   // nonexistent metadata block
    ] {
        let mut b = UNPACKED.to_vec();
        let size = if at < 96 { 8 } else { 4 };
        b[at..at + size].copy_from_slice(&value.to_le_bytes()[..size]);
        let f = Folder::new();
        assert!(
            open(&f.write("image", &b), &budget(), None).is_err(),
            "accepted {at}"
        );
    }
    // Point Notes at the root itself, matching the root's inode number.
    let mut b = UNPACKED.to_vec();
    b[root_dir + 29..root_dir + 33].copy_from_slice(&[184, 0, 5, 0]);
    let f = Folder::new();
    assert!(open(&f.write("cyclic", &b), &budget(), None).is_err());
    let mut b = SQ.to_vec();
    b[4472..4480].fill(255);
    assert!(open(&f.write("fragment", &b), &budget(), None).is_err());
}

#[test]
fn squashfs_charges_decoded_metadata_separately_and_rejects_a_second_attempt() {
    let f = Folder::new();
    let path = f.write("compressed", SQ);
    let b = TraversalBudget::new(
        TraversalLimits {
            max_decoded_bytes: 338,
            ..Default::default()
        },
        &CancellationToken::new(),
    );
    let doc = open(&path, &b, None).unwrap();
    assert_eq!(b.usage().decoded_bytes, 338);
    assert_eq!(b.usage().memory_bytes, 0);
    assert!(matches!(
        open(&path, &b, None),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(
        read_entry(&doc, entry(&doc, "Guide.txt")).unwrap(),
        b"Read the field notes.\n"
    );
    let b = TraversalBudget::new(
        TraversalLimits {
            max_memory_bytes: 256,
            ..Default::default()
        },
        &CancellationToken::new(),
    );
    assert!(matches!(
        open(&path, &b, None),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(b.usage().memory_bytes, 0);
    let mut d = SQ.to_vec();
    d[20] = 7;
    assert!(
        matches!(open(&f.write("other",&d),&budget(),None),Err(ArchiveError::Unsupported(e))if e.contains("SquashFS")&&e.contains('7'))
    );
}

/// `mkfs.cramfs` made it from an empty folder.
#[test]
fn a_cramfs_volume_without_a_file_opens() {
    let image = include_bytes!("../../../../../../../tests/fixtures/disk/empty.cramfs");
    let f = Folder::new();
    let doc = open(&f.write("disk", image), &budget(), None).unwrap();
    assert!(doc.entries.is_empty());
}

/// The traversal counts the buffers of a decoder. The list of the files grows
/// with the volume and is not one of them.
#[test]
fn a_long_list_does_not_count_as_a_buffer_of_the_traversal() {
    let image = include_bytes!("../../../../../../../tests/fixtures/disk/squashfs/many-names.sqfs");
    let f = Folder::new();
    // The blocks of a file take up to 5 MiB, and the 3,000 names 3 MiB more.
    let limits = TraversalLimits {
        max_memory_bytes: 6 << 20,
        ..Default::default()
    };
    let b = TraversalBudget::new(limits, &CancellationToken::new());
    let doc = open(&f.write("names", image), &b, None).unwrap();
    assert_eq!(doc.entries.len(), 3000);
}

#[test]
fn cramfs_image_crc_spends_reads_and_scratch_but_not_metadata_bytes() {
    let f = Folder::new();
    let path = f.write("disk", LE);
    let b = budget();
    let limits = ArchiveLimits {
        max_metadata_bytes: 4096,
        ..Default::default()
    };
    let policy = FilenamePolicy::default();
    let request = OpenRequest::new(&policy, &limits, &b);
    let doc = builtin_registry().open_request(&path, &request).unwrap();
    assert_eq!(doc.entries.len(), 5);
    assert!(b.usage().read_bytes >= LE.len() as u64);
    assert!(b.usage().peak_memory_bytes >= LE.len() as u64);
    let fewer = ArchiveLimits {
        max_read_bytes: LE.len() as u64,
        ..Default::default()
    };
    let request = OpenRequest::new(&policy, &fewer, &b);
    assert!(matches!(
        builtin_registry().open_request(&path, &request),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

#[test]
fn opening_a_fragment_uses_the_nested_workspace_allowance_before_decoding() {
    let f = Folder::new();
    let doc = open(&f.write("directory", LONG), &budget(), None).unwrap();
    let id = entry(&doc, "Page number 0001.txt");
    let b = TraversalBudget::new(
        TraversalLimits {
            max_memory_bytes: 4096,
            ..Default::default()
        },
        &CancellationToken::new(),
    );
    assert!(matches!(
        nested(&doc, id, &b, None),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(b.usage().decoded_bytes, 0);
    assert_eq!(b.usage().memory_bytes, 0);
    assert_eq!(b.usage().temp_bytes, 0);
}

#[test]
fn linux_names_can_be_read_even_where_they_cannot_be_written() {
    for data in [LE, UNPACKED] {
        for name in ["Guide:txt", r"Guide\txt"] {
            let mut image = data.to_vec();
            let at = image.windows(9).position(|s| s == b"Guide.txt").unwrap();
            image[at..at + 9].copy_from_slice(name.as_bytes());
            if data == LE {
                crc(&mut image);
            }
            let f = Folder::new();
            let doc = open(&f.write("disk", &image), &budget(), None).unwrap();
            let id = entry(&doc, name);
            assert_eq!(read_entry(&doc, id).unwrap(), b"Read the field notes.\n");
            let plan = |entry_id| {
                plan_extraction(
                    &doc,
                    &ExtractionSelection::Entries(vec![entry_id]),
                    &ExtractionLimits::default(),
                    &CancellationToken::new(),
                )
                .unwrap()
            };
            let written = if cfg!(windows) { "Guide_txt" } else { name };
            assert_eq!(plan(id).entries[0].path, written);
            plan(entry(&doc, "Notes/Blue.txt"));
        }
    }
}

#[test]
fn a_block_larger_than_its_recorded_size_is_damaged() {
    let mut image = LE.to_vec();
    image[80] = 21;
    crc(&mut image);
    let f = Folder::new();
    let doc = open(&f.write("disk", &image), &budget(), None).unwrap();
    let result = read_entry(&doc, entry(&doc, "Guide.txt"));
    assert!(
        matches!(result, Err(ArchiveError::InvalidArchive(_))),
        "{result:?}"
    );
}

#[test]
fn fragment_work_remains_in_progress_across_sparse_and_stored_blocks() {
    let data = include_bytes!("../../../../../../../tests/fixtures/disk/mixed.sqfs");
    let f = Folder::new();
    let doc = open(&f.write("disk", data), &budget(), None).unwrap();
    let cancel = CancellationToken::new();
    let mut s = begin_stream(&doc, &StreamLimits::default(), &cancel).unwrap();
    let mut progress = Vec::new();
    for name in ["Red", "Samples.bin"] {
        s.copy_entry(entry(&doc, name), &mut Vec::new(), &mut |e| {
            progress.push(e.bytes_discarded)
        })
        .unwrap();
    }
    assert_eq!(progress.first(), Some(&320));
    assert!(
        progress.windows(2).all(|pair| pair[0] <= pair[1]),
        "{progress:?}"
    );
    assert_eq!(progress.last(), Some(&s.finish().unwrap().bytes_discarded));
}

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
    assert_eq!(doc.entry(id).unwrap().posix_permissions, Some(0o644));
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
