//! The checked-in files come from sfdisk and GNU Parted. Changes to
//! table fields below stay in memory or in a private, regular test file.
use super::*;

const MBR: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/mbr-extended.img");
const GPT: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/gpt-512.img");
const LARGE: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/gpt-4096.img");
const APPLE: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/apple.img");

fn table(data: &[u8]) -> (Folder, ArchiveSnapshot) {
    let dir = Folder::new();
    let path = dir.write("input.bin", data);
    let doc = open(&path, &budget(), None).unwrap();
    (dir, doc)
}

fn geometry(doc: &ArchiveSnapshot, id: EntryId, key: &str) -> String {
    doc.session
        .metadata_properties(Some(id))
        .format_details
        .into_iter()
        .find(|f| f.label == key)
        .unwrap_or_else(|| panic!("no {key}"))
        .value
}

#[test]
fn the_map_and_free_space_are_not_data_partitions() {
    for (input, format, count, slot, name, start, len) in [
        (MBR, "mbr", 3, 6, "Partition 6.img", 90 * 512, 40 * 512),
        (
            GPT,
            "gpt",
            2,
            2,
            "Partition 2 - Files.img",
            50 * 512,
            8 * 512,
        ),
        (
            LARGE,
            "gpt",
            2,
            2,
            "Partition 2 - Files.img",
            50 * 4096,
            8 * 4096,
        ),
        (
            APPLE,
            "apm",
            2,
            2,
            "Partition 2 - Archive.img",
            64 * 512,
            36 * 512,
        ),
        (
            include_bytes!("../../../../../../tests/fixtures/disk/apple-2048.img").as_slice(),
            "apm",
            2,
            2,
            "Partition 2 - Archive.img",
            64 * 2048,
            36 * 2048,
        ),
        (
            include_bytes!("../../../../../../tests/fixtures/disk/apple-4096.img").as_slice(),
            "apm",
            2,
            2,
            "Partition 2 - Archive.img",
            64 * 4096,
            36 * 4096,
        ),
    ] {
        let (_dir, doc) = table(input);
        assert_eq!(doc.capabilities().format.id, format);
        assert_eq!(doc.entries.len(), count);
        let id = entry(&doc, name);
        assert_eq!(geometry(&doc, id, "Partition"), slot.to_string());
        assert_eq!(geometry(&doc, id, "Byte offset"), start.to_string());
        assert_eq!(geometry(&doc, id, "Length"), len.to_string());
        let data = read_entry(&doc, id).unwrap();
        assert_eq!(&data[..12], b"Field notes\n");
        assert_eq!(data, &input[start..start + len]);
        assert!(!doc.capabilities().format.write);
    }
}

#[test]
fn the_raw_disk_is_an_explicit_alternative_never_a_second_extracted_copy() {
    let dir = Folder::new();
    let path = dir.write("input", GPT);
    let choices = detect_file(&path, &budget()).unwrap();
    assert!(choices.interpretations.iter().any(|i| i.id == "raw-disk@0"));
    let doc = open(&path, &budget(), Some("raw-disk")).unwrap();
    assert_eq!(doc.entries.len(), 1);
    assert_eq!(read_entry(&doc, 0).unwrap(), GPT);
    assert!(
        open(&path, &budget(), None)
            .unwrap()
            .entries
            .iter()
            .all(|e| e.size != GPT.len() as u64)
    );
}

fn invalid(data: &[u8], reason: &str) {
    let dir = Folder::new();
    let path = dir.write("image.img", data);
    let error = open(&path, &budget(), None).expect_err("ambiguous disk was accepted");
    assert!(
        matches!(error,ArchiveError::InvalidArchive(ref s) if s.to_ascii_lowercase().contains(reason)),
        "expected {reason}, got {error:?}"
    );
}

#[test]
fn an_unknown_partition_type_stays_a_slice_and_a_vacant_table_is_empty() {
    let mut data = MBR.to_vec();
    data[450] = 0xfe;
    data[512..520].copy_from_slice(b"EFI PART");
    let (_dir, doc) = table(&data);
    assert_eq!(geometry(&doc, 0, "Type"), "0xFE");
    assert_eq!(read_entry(&doc, 0).unwrap(), &data[512..9 * 512]);
    data[446..510].fill(0);
    assert!(table(&data).1.entries.is_empty());
    assert!(open(&Folder::new().write("text", &[0; 512]), &budget(), None).is_err());
}

#[test]
fn empty_original_tables_have_no_synthetic_members() {
    for (bytes, format) in [
        (
            include_bytes!("../../../../../../tests/fixtures/disk/empty-gpt.img").as_slice(),
            "gpt",
        ),
        (
            include_bytes!("../../../../../../tests/fixtures/disk/empty-dos.img").as_slice(),
            "mbr",
        ),
        (
            include_bytes!("../../../../../../tests/fixtures/disk/apple-empty.img").as_slice(),
            "apm",
        ),
    ] {
        let (_dir, doc) = table(bytes);
        assert_eq!(doc.capabilities().format.id, format);
        assert!(doc.entries.is_empty());
    }
}

#[test]
fn a_gpt_beside_an_ordinary_mbr_is_named_and_offered() {
    for (bytes, sector) in [(GPT, 512), (LARGE, 4096)] {
        for missing in [0, sector, bytes.len() - sector] {
            let mut disk = bytes.to_vec();
            disk[450] = 0x83;
            if missing > 0 {
                disk[missing..missing + 8].fill(0);
            }
            let dir = Folder::new();
            let path = dir.write("image.img", &disk);
            let doc = open(&path, &budget(), None).unwrap();
            assert_eq!(doc.capabilities().format.id, "mbr");
            assert!(
                doc.warnings
                    .iter()
                    .any(|w| w.contains("GUID partition table"))
            );
            let table = open(&path, &budget(), Some("gpt")).unwrap();
            assert_eq!(table.entries.len(), 2);
        }
    }
}

#[test]
fn an_extended_chain_cannot_loop_move_its_table_into_data_or_leave_its_container() {
    for (relative, why) in [(0u32, "repeated"), (1, "overlap"), (143, "outside")] {
        let mut data = MBR.to_vec();
        let link = 16 * 512 + 462;
        data[link + 8..link + 12].copy_from_slice(&relative.to_le_bytes());
        invalid(&data, why);
    }
    let mut data = MBR.to_vec();
    data[89 * 512 + 510] = 0;
    invalid(&data, "signature");
    let mut data = MBR.to_vec();
    data[458..462].copy_from_slice(&18_u32.to_le_bytes());
    invalid(&data, "overlap");
    invalid(&MBR[..MBR.len() - 512], "outside");
}

fn header(data: &mut [u8], i: usize) {
    data[i + 16..i + 20].fill(0);
    let crc = crc32fast::hash(&data[i..i + 92]);
    data[i + 16..i + 20].copy_from_slice(&crc.to_le_bytes());
}

#[test]
fn the_primary_gpt_decides_and_what_does_not_match_is_a_warning() {
    let backup = GPT.len() - 512;
    let warned = |data: &[u8], reason: &str| {
        let (_dir, doc) = table(data);
        assert_eq!(doc.entries.len(), 2, "{reason}");
        let found = doc.warnings.iter().any(|w| w.contains(reason));
        assert!(found, "expected {reason}, got {:?}", doc.warnings);
    };
    let mut data = GPT.to_vec();
    data[462..478].copy_from_slice(&MBR[446..462]);
    let (_dir, doc) = table(&data);
    assert_eq!(doc.capabilities().format.id, "gpt");
    // One bit of the first header, and one of its table.
    for at in [512 + 56, 1024 + 56] {
        let mut data = GPT.to_vec();
        data[at] ^= 1;
        warned(&data, "checksum");
        data[backup + 56] ^= 1;
        invalid(&data, "checksum");
    }
    let mut data = GPT.to_vec();
    data[backup + 56] ^= 1;
    header(&mut data, backup);
    warned(&data, "another table");
    let mut data = GPT.to_vec();
    data[512 + 72..512 + 80].fill(255);
    header(&mut data, 512);
    warned(&data, "outside the image");
    warned(&GPT[..GPT.len() - 512], "ends before the backup");
}

#[test]
fn gpt_checks_the_ranges_even_when_both_tables_and_all_four_crcs_agree() {
    let mut data = GPT.to_vec();
    let end = GPT.len() - 512;
    for (h, t) in [(512, 1024), (end, end - 16384)] {
        data[t + 128 + 32..t + 128 + 40].copy_from_slice(&43_u64.to_le_bytes());
        let crc = crc32fast::hash(&data[t..t + 16384]);
        data[h + 88..h + 92].copy_from_slice(&crc.to_le_bytes());
        header(&mut data, h);
    }
    let (_dir, doc) = table(&data);
    assert!(doc.warnings.iter().any(|w| w.contains("overlap")));
}

#[test]
fn an_apple_partition_cannot_own_map_blocks_and_counts_are_consistent() {
    let mut data = APPLE.to_vec();
    data[2 * 512 + 8..2 * 512 + 12].copy_from_slice(&2_u32.to_be_bytes());
    invalid(&data, "overlap");
    let mut data = APPLE.to_vec();
    data[2 * 512 + 7] = 3;
    invalid(&data, "count");
    let mut data = APPLE.to_vec();
    data[512 + 4..512 + 8].fill(0xff);
    invalid(&data, "map");
}

#[test]
fn a_partition_child_is_bounded_even_after_the_table_closes_and_detects_replacement() {
    let mut data = MBR.to_vec();
    let mut contents = zip(&[("Note", b"Blue")]);
    let remaining = 4096 - contents.len();
    let p = contents.len() - 2;
    contents[p..].copy_from_slice(&(remaining as u16).to_le_bytes());
    contents.resize(4096, 0);
    data[512..9 * 512].copy_from_slice(&contents);
    let dir = Folder::new();
    let path = dir.write("image", &data);
    let limits = TraversalLimits {
        max_temp_bytes: 0,
        ..Default::default()
    };
    let budget = TraversalBudget::new(limits, &CancellationToken::new());
    let parent = open(&path, &budget, None).unwrap();
    let child = nested(&parent, 0, &budget, Some(0)).unwrap();
    drop(parent);
    let origin = &child.origin.as_ref().unwrap().source;
    assert_eq!(origin.len(), 4096);
    assert_eq!(origin.read_at(4095, &mut [0; 16]).unwrap(), 1);
    assert_eq!(origin.read_at(4096, &mut [0; 16]).unwrap(), 0);
    assert_eq!(read_entry(&child, 0).unwrap(), b"Blue");
    replace(&path, &data);
    assert!(matches!(
        read_entry(&child, 0),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn a_directory_outside_the_partition_cannot_be_read_from_the_parent_file() {
    let mut data = MBR.to_vec();
    let contents = zip(&[("Note", &[7; 4096])]);
    data[512..512 + contents.len()].copy_from_slice(&contents);
    let (_dir, parent) = table(&data);
    assert!(nested(&parent, 0, &budget(), None).is_err());
}

#[test]
fn raw_by_label_id_or_offset_keeps_the_detected_partition_table() {
    let dir = Folder::new();
    let path = dir.write("input.img", LARGE);
    for choice in ["Raw disk image", "raw-disk@0", "raw-disk"] {
        let doc = open(&path, &budget(), Some(choice)).unwrap();
        let layer = &doc.location.as_ref().unwrap().layers[0];
        assert_eq!(layer.interpretation.format, "raw-disk");
        assert_eq!(doc.capabilities().format.id, layer.interpretation.format);
        assert!(
            layer.alternatives.iter().any(|a| a.id == "gpt@0"),
            "{choice}"
        );
        assert_eq!(read_entry(&doc, 0).unwrap(), LARGE);
    }
}

#[test]
fn raw_disk_requires_a_disk_and_represents_the_whole_input() {
    let dir = Folder::new();
    let other = dir.write("random.img", b"unrelated file");
    assert!(open(&other, &budget(), Some("raw-disk")).is_err());
    let path = dir.write("input.img", LARGE);
    let doc = open(&path, &budget(), Some("raw-disk")).unwrap();
    assert_eq!(doc.session.unlisted_part(), None);
}

#[test]
fn gpt_keeps_original_label_bytes_independently_of_the_display_path() {
    let (_dir, doc) = table(GPT);
    assert_eq!(doc.entries[1].raw_name_hex, "460069006c0065007300");
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_whole_file_reader_keeps_the_partition_download_mark() {
    let dir = Folder::new();
    let mut image = MBR.to_vec();
    let tar = tar_of("Guide.txt", b"Field notes");
    image[512..512 + tar.len()].copy_from_slice(&tar);
    let path = dir.write("field.img", &image);
    #[cfg(target_os = "macos")]
    rustix::fs::setxattr(
        &path,
        "com.apple.quarantine",
        b"0081;00000000;ArcForge test;",
        rustix::fs::XattrFlags::empty(),
    )
    .unwrap();
    #[cfg(windows)]
    {
        let mut mark = path.as_os_str().to_owned();
        mark.push(":Zone.Identifier");
        fs::write(mark, b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    }
    let parent = open(&path, &budget(), None).unwrap();
    let child = nested(&parent, 0, &budget(), None).unwrap();
    let cancel = CancellationToken::new();
    let limits = StreamLimits::default();
    for doc in [&parent, &child] {
        let stream = begin_stream(doc, &limits, &cancel).unwrap();
        assert!(
            stream.download_mark().unwrap().is_some(),
            "{}",
            doc.capabilities().format.id
        );
    }
}

#[test]
fn the_partition_window_rejects_outside_offsets_before_asking_its_parent() {
    let (_dir, doc) = table(LARGE);
    let extent = doc.session.entry_window(1).unwrap().unwrap();
    let host = Unreadable::new(u64::MAX);
    let file = SourceSlice::new(
        host.clone(),
        u64::MAX - LARGE.len() as u64,
        LARGE.len() as u64,
    )
    .unwrap();
    let part = SourceSlice::new(Arc::new(file), extent.start(), extent.len()).unwrap();
    for at in [extent.len(), extent.len() + 1, u64::MAX] {
        assert_eq!(part.read_at(at, &mut [0; 16]).unwrap(), 0);
    }
    assert_eq!(host.reads.load(Ordering::SeqCst), 0);
    assert_eq!(part.read_at(extent.len() - 1, &mut [0; 16]).unwrap(), 1);
    assert_eq!(host.reads.load(Ordering::SeqCst), 1);
}

// Use filesystems with sparse writes by default. Windows runs the
// synthetic range test above without reserving a multigigabyte file.
#[cfg(unix)]
#[test]
fn a_small_partition_can_start_above_four_gibibytes() {
    use std::io::{Seek as _, SeekFrom};
    let mut mbr = MBR[..512].to_vec();
    mbr[462..510].fill(0);
    let first = (1u32 << 23) + 1;
    let offset = u64::from(first) * 512;
    mbr[454..458].copy_from_slice(&first.to_le_bytes());
    mbr[458..462].copy_from_slice(&1u32.to_le_bytes());
    let dir = Folder::new();
    let path = dir.write("large", &mbr);
    let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.seek(SeekFrom::Start(offset)).unwrap();
    file.write_all(&[0x5a; 512]).unwrap();
    drop(file);
    let limits = TraversalLimits {
        max_read_bytes: 1024 * 1024,
        ..Default::default()
    };
    let small = TraversalBudget::new(limits, &CancellationToken::new());
    let doc = open(&path, &small, None).unwrap();
    assert_eq!(geometry(&doc, 0, "Byte offset"), offset.to_string());
    assert_eq!(read_entry(&doc, 0).unwrap(), [0x5a; 512]);
}

#[test]
fn partition_reads_share_the_open_budget() {
    let dir = Folder::new();
    let path = dir.write("input", GPT);
    let limits = ArchiveLimits {
        max_metadata_bytes: 1024,
        ..Default::default()
    };
    let result = open_archive(
        &path,
        &FilenamePolicy::default(),
        &limits,
        &CancellationToken::new(),
    );
    assert!(
        matches!(result, Err(ArchiveError::LimitExceeded(_))),
        "{result:?}"
    );
}

#[test]
fn direct_lha_reads_a_partition_in_place_without_staging_a_file() {
    let member = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/libarchive-lha/test_read_format_lha_lh6.lzh"),
    )
    .unwrap();
    let mut image = MBR.to_vec();
    image[512..9 * 512].fill(0);
    image[512..512 + member.len()].copy_from_slice(&member);
    let dir = Folder::new();
    let path = dir.write("archive.img", &image);
    let traversal = TraversalBudget::new(
        TraversalLimits {
            max_temp_bytes: 0,
            ..Default::default()
        },
        &CancellationToken::new(),
    );
    let parent = open(&path, &traversal, None).unwrap();
    let child = nested(&parent, 0, &traversal, Some(0)).unwrap();
    assert_eq!(child.capabilities.provider, "lha-rs");
    drop(parent);
    assert_eq!(
        read_entry(&child, entry(&child, "file2")).unwrap().len(),
        78
    );
    assert_eq!(traversal.usage().temp_bytes, 0);
}
