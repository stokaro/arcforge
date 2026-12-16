//! Text-only examples. No input contains boot code or refers to a device.
use super::*;

macro_rules! reference {
    ($file:literal) => {
        include_bytes!(concat!("../../../../../tests/fixtures/firmware/", $file)).as_slice()
    };
}

fn read(file: &TempArchive, limits: &ArchiveLimits) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive(
        &file.path,
        &FilenamePolicy::default(),
        limits,
        &CancellationToken::new(),
    )
}

fn bytes(doc: &ArchiveSnapshot, path: &str) -> Vec<u8> {
    let entry = doc
        .entries
        .iter()
        .find(|e| e.name.display == path)
        .unwrap_or_else(|| {
            panic!(
                "missing {path} in {:?}",
                doc.entries
                    .iter()
                    .map(|e| &e.name.display)
                    .collect::<Vec<_>>()
            )
        });
    preview_entry(
        doc,
        entry.id,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
    .bytes
}

fn malformed(bytes: &[u8], reason: &str) {
    let file = TempArchive::new(bytes);
    let error = read(&file, &Default::default()).expect_err("bad data was accepted");
    assert!(
        matches!(error,ArchiveError::InvalidArchive(ref s) if s.contains(reason)),
        "expected {reason}, got {error:?}"
    );
}

fn record(ty: u8, address: u16, data: &[u8]) -> Vec<u8> {
    let [a, b] = address.to_be_bytes();
    let mut fields = vec![data.len() as u8, a, b, ty];
    fields.extend_from_slice(data);
    fields.push(sum(&fields).wrapping_neg());
    let mut s = String::from(":");
    for byte in fields {
        use std::fmt::Write;
        write!(s, "{byte:02X}").unwrap();
    }
    s.push('\n');
    s.into_bytes()
}

fn sum(data: &[u8]) -> u8 {
    data.iter().copied().fold(0, u8::wrapping_add)
}

fn detail(doc: &ArchiveSnapshot, path: &str, label: &str) -> String {
    let id = doc
        .entries
        .iter()
        .find(|e| e.name.display == path)
        .unwrap()
        .id;
    let props = doc.session.metadata_properties(Some(id));
    props
        .format_details
        .iter()
        .find(|d| d.label == label)
        .unwrap_or_else(|| panic!("{label} for {path}: {:?}", props.format_details))
        .value
        .clone()
}

#[test]
fn intel_hex_preserves_each_line_and_collects_only_adjacent_bytes() {
    let input = reference!("notes.ihex");
    let file = TempArchive::new(input);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(doc.capabilities().format.id, "ihex");
    assert!(!doc.capabilities().format.write);
    assert_eq!(doc.entries.len(), 4);
    let source = (1..=3)
        .flat_map(|i| bytes(&doc, &format!("Records/{i:06}.hex")))
        .collect::<Vec<_>>();
    assert_eq!(source, input);
    let at = "Data/0x00000000.bin";
    assert_eq!(bytes(&doc, at), b"A line of blue text.\n");
    assert!(detail(&doc, at, "Source records").contains('2'));
    assert!(detail(&doc, at, "Transformation").contains("hex"));
    assert_eq!(fs::read(&file.path).unwrap(), input);
}

#[test]
fn intel_hex_gaps_and_high_addresses_cost_no_storage() {
    let file = TempArchive::new(reference!("sparse.ihex"));
    let limits = ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(64 * 1024),
        ..Default::default()
    };
    let doc = read(&file, &limits).unwrap();
    assert_eq!(doc.entries.len(), 7);
    assert_eq!(bytes(&doc, "Data/0x00010200.bin"), b"offset one\n");
    let high = "Data/0xFFFFFE00.bin";
    assert_eq!(bytes(&doc, high), b"offset two\n");
    assert!(detail(&doc, high, "Address").contains("FFFFFE00"));
    assert!(doc.entries.iter().all(|e| e.size < 100));
}

#[test]
fn intel_hex_segments_unknown_records_and_starts_are_distinct() {
    let extra = record(0x71, 0, b"opaque");
    let input = [
        record(2, 0, &[0x12, 0x34]),
        record(0, 0x20, b"tag"),
        extra.clone(),
        record(3, 0, &[0x12, 0x34, 0, 0x20]),
        record(1, 0, &[]),
    ]
    .concat();
    let file = TempArchive::new(&input[..input.len() - 1]);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(bytes(&doc, "Data/0x00012360.bin"), b"tag");
    assert_eq!(bytes(&doc, "Records/000003.hex"), extra);
    assert_eq!(bytes(&doc, "Records/000005.hex"), b":00000001FF");
    assert!(doc.warnings.iter().any(|w| w.contains("71")));
    assert!(
        doc.session
            .metadata_properties(None)
            .format_details
            .iter()
            .any(|d| d.label == "Start address" && d.value.contains("12360"))
    );
}

#[test]
fn intel_hex_refuses_bad_lengths_sums_overlaps_and_invalid_extension_sequences() {
    let eof = record(1, 0, &[]);
    let row = record(0, 7, b"four");
    let top = record(4, 0, &[255, 255]);
    for (parts, reason) in [
        (vec![b":010000004100\n".to_vec(), eof.clone()], "checksum"),
        (vec![b":0200000041BE\n".to_vec(), eof.clone()], "length"),
        (vec![row.clone()], "end-of-file"),
        (vec![row.clone(), eof.clone(), row.clone()], "after"),
        (
            vec![row.clone(), record(0, 9, b"other"), eof.clone()],
            "overlap",
        ),
        (vec![row.clone(), row.clone(), eof.clone()], "overlap"),
        (
            vec![top.clone(), record(0, 65535, b"two"), eof.clone()],
            "boundary",
        ),
        (
            vec![record(4, 1, &[1, 2]), row.clone(), eof.clone()],
            "address",
        ),
        (vec![record(2, 0, &[1]), row.clone(), eof.clone()], "length"),
        (
            vec![top.clone(), record(2, 0, &[1, 2]), eof.clone()],
            "mode",
        ),
        (
            vec![
                record(5, 0, &[1, 2, 3, 4]),
                record(5, 0, &[1, 2, 3, 4]),
                eof.clone(),
            ],
            "start",
        ),
        (vec![record(7, 0, b"?"), row, eof.clone()], "unknown"),
        (vec![record(1, 1, &[])], "address"),
    ] {
        malformed(&parts.concat(), reason);
    }
    let file = TempArchive::new(&[top, record(0, 65535, b"x"), eof].concat());
    assert_eq!(
        bytes(
            &read(&file, &Default::default()).unwrap(),
            "Data/0xFFFFFFFF.bin"
        ),
        b"x"
    );
}

const ROOT: &str = "Files/001/Sections/001";

#[test]
fn a_volume_and_its_file_show_the_same_section_and_keep_the_original_data() {
    for input in [reference!("notes.fv"), reference!("notes.ffs")] {
        let file = TempArchive::new(input);
        let doc = read(&file, &Default::default()).unwrap();
        assert_eq!(doc.capabilities().format.id, "uefi");
        assert!(!doc.capabilities().format.write);
        assert_eq!(bytes(&doc, "Files/001/File.ffs"), reference!("notes.ffs"));
        assert_eq!(
            bytes(&doc, &format!("{ROOT}/Section.bin")),
            &reference!("notes.ffs")[24..]
        );
        let name = format!("{ROOT}/Data.bin");
        assert_eq!(bytes(&doc, &name), b"A line of blue text.\n");
        assert_eq!(
            detail(&doc, &name, "Source offset"),
            if input.len() == 4096 { "100" } else { "28" }
        );
        assert!(doc.session.unlisted_part().is_some());
        assert_eq!(fs::read(&file.path).unwrap(), input);
    }
}

#[test]
fn nested_sections_keep_raw_bytes_and_identify_the_decoded_child() {
    let image = reference!("nested.fv");
    let file = TempArchive::new(image);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(
        bytes(&doc, &format!("{ROOT}/Decoded/001/Data.bin")),
        b"One record.\n"
    );
    let guided = "Files/001/Sections/002";
    assert_eq!(
        bytes(&doc, &format!("{guided}/Section.bin")),
        &image[124..72 + reference_size(image)]
    );
    let child = format!("{guided}/Decoded/001/Data.bin");
    assert_eq!(bytes(&doc, &child), b"Archive section\n".repeat(20));
    assert!(detail(&doc, &child, "Transformation").contains("LZMA"));
    assert_eq!(detail(&doc, &child, "Source offset"), "124");
}

fn reference_size(bytes: &[u8]) -> usize {
    u32::from_le_bytes([bytes[92], bytes[93], bytes[94], 0]) as usize
}

fn fixture_with_sections(body: &[u8]) -> Vec<u8> {
    let mut v = reference!("notes.fv").to_vec();
    v[96..].fill(0xff);
    v[96..96 + body.len()].copy_from_slice(body);
    v[92..95].copy_from_slice(&((body.len() + 24) as u32).to_le_bytes()[..3]);
    v[88..90].fill(0);
    v[88] = sum(&v[72..95]).wrapping_neg();
    v[89] = sum(body).wrapping_neg();
    v
}

#[test]
fn unknown_sections_remain_raw_and_unsupported_compression_is_visible() {
    let image = fixture_with_sections(&[8, 0, 0, 0x72, 1, 2, 3, 4, 10, 0, 0, 1, 4, 0, 0, 0, 1, 7]);
    let file = TempArchive::new(&image);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(bytes(&doc, &format!("{ROOT}/Section.bin")), &image[96..104]);
    assert_eq!(
        bytes(&doc, "Files/001/Sections/002/Section.bin"),
        &image[104..114]
    );
    assert!(doc.warnings.iter().any(|w| w.contains("0x72")));
    assert!(doc.warnings.iter().any(|w| w.contains("compression")));
}

#[test]
fn a_bad_volume_file_or_section_is_rejected_at_its_own_boundary() {
    for (at, reason) in [
        (50, "volume checksum"),
        (88, "file header checksum"),
        (100, "file data checksum"),
        (95, "state"),
    ] {
        let mut v = reference!("notes.fv").to_vec();
        v[at] ^= 1;
        malformed(&v, reason);
    }
    malformed(&reference!("notes.fv")[..120], "volume length");
    malformed(&fixture_with_sections(&[3, 0, 0, 0x19]), "section length");
    malformed(&fixture_with_sections(&[7, 0, 0, 0x19]), "section length");
    malformed(
        &fixture_with_sections(&[10, 0, 0, 1, 4, 0, 0, 0, 0, 1]),
        "uncompressed",
    );
    malformed(
        &fixture_with_sections(&[
            24, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0,
        ]),
        "data offset",
    );
}

#[test]
fn nested_sections_obey_the_whole_jobs_depth_time_and_memory_limits() {
    let mut body = vec![4, 0, 0, 0x19];
    for _ in 0..24 {
        let n = body.len() as u32;
        let mut outer = (n + 9).to_le_bytes().to_vec();
        outer[3] = 1;
        outer.extend(n.to_le_bytes());
        outer.push(0);
        outer.extend(body);
        body = outer;
    }
    let file = TempArchive::new(&fixture_with_sections(&body));
    assert!(
        matches!(read(&file,&Default::default()),Err(ArchiveError::LimitExceeded(s)) if s.contains("depth"))
    );
    let file = TempArchive::new(reference!("nested.fv"));
    for limits in [
        ArchiveLimits {
            max_entries: 5,
            ..Default::default()
        },
        ArchiveLimits {
            max_read_bytes: 100,
            ..Default::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 300,
            ..Default::default()
        },
        ArchiveLimits {
            operation_timeout: std::time::Duration::ZERO,
            ..Default::default()
        },
    ] {
        assert!(matches!(
            read(&file, &limits),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
    let small = ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(32768),
        ..Default::default()
    };
    assert!(matches!(
        read(&file, &small),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(matches!(
        open_archive(
            &file.path,
            &Default::default(),
            &Default::default(),
            &cancel
        ),
        Err(ArchiveError::Cancelled)
    ));
}

#[test]
fn memory_refusal_includes_the_held_file_and_reuses_the_original_policy() {
    let file = TempArchive::new(reference!("nested.fv"));
    for (policy, wanted) in [
        (
            DecoderMemory::Allowed(32768),
            MemoryLimit::Allowed { bytes: 32768 },
        ),
        (
            DecoderMemory::Background(32768),
            MemoryLimit::Background { bytes: 32768 },
        ),
    ] {
        let mut options = ArchiveLimits {
            decoder_memory: policy,
            ..Default::default()
        };
        let Err(ArchiveError::MemoryNeeded { needed, limit }) = read(&file, &options) else {
            panic!("expected a decoder refusal");
        };
        assert_eq!(limit, wanted);
        options.decoder_memory = DecoderMemory::Allowed(needed);
        let doc = read(&file, &options).unwrap();
        assert_eq!(
            bytes(&doc, "Files/001/Sections/002/Decoded/001/Data.bin"),
            b"Archive section\n".repeat(20)
        );
    }
}

#[test]
fn linear_data_may_cross_a_64k_boundary_without_wrapping() {
    let input = [
        record(4, 0, &[0, 1]),
        record(0, 0xffff, b"ab"),
        record(4, 0, &[0, 2]),
        record(0, 1, b"c"),
        record(1, 0, &[]),
    ]
    .concat();
    let file = TempArchive::new(&input);
    let doc = read(&file, &Default::default()).unwrap();
    let path = "Data/0x0001FFFF.bin";
    assert_eq!(bytes(&doc, path), b"abc");
    assert_eq!(
        detail(&doc, path, "Address"),
        "0x0001FFFF through 0x00020001"
    );
    malformed(
        &[
            record(2, 0, &[0, 1]),
            record(0, 0xffff, b"ab"),
            record(1, 0, &[]),
        ]
        .concat(),
        "boundary",
    );
}

#[test]
fn a_volume_marker_in_an_ordinary_file_remains_file_content() {
    let mut input = reference!("notes.ffs").to_vec();
    input[40..44].copy_from_slice(b"_FVH");
    input[17] = sum(&input[24..]).wrapping_neg();
    let file = TempArchive::new(&input);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(bytes(&doc, "Files/001/File.ffs"), input);
}

#[test]
fn a_guided_section_cannot_exceed_the_remaining_output_or_hide_a_trailer() {
    let image = reference!("nested.fv");
    let mut body = image[96..72 + reference_size(image)].to_vec();
    let mut huge = body.clone();
    huge[57..65].copy_from_slice(&u64::MAX.to_le_bytes());
    let file = TempArchive::new(&fixture_with_sections(&huge));
    assert!(
        matches!(read(&file,&ArchiveLimits::user_started()),Err(ArchiveError::LimitExceeded(s)) if s.contains("decoded section bytes"))
    );
    let file = TempArchive::new(image);
    let small = ArchiveLimits {
        max_metadata_bytes: 4400,
        ..Default::default()
    };
    assert!(
        matches!(read(&file,&small),Err(ArchiveError::LimitExceeded(s)) if s.contains("decoded section bytes"))
    );
    body.push(0x01);
    body[28] += 1;
    let file = TempArchive::new(&fixture_with_sections(&body));
    assert!(read(&file, &Default::default()).is_err());
}

#[test]
fn a_volume_cannot_hide_a_bad_block_map_or_data_after_the_erased_space() {
    let mut volume = reference!("notes.fv").to_vec();
    volume[56] = 2;
    reevaluate_header(&mut volume);
    malformed(&volume, "block map");
    let mut volume = reference!("notes.fv").to_vec();
    volume[300] = 0x21;
    malformed(&volume, "free space");
    let mut single = reference!("notes.ffs").to_vec();
    single.push(0);
    malformed(&single, "standalone file length");
}

fn reevaluate_header(volume: &mut [u8]) {
    volume[50..52].fill(0);
    let sum = volume[..72]
        .as_chunks::<2>()
        .0
        .iter()
        .fold(0u16, |n, w| n.wrapping_add(u16::from_le_bytes(*w)));
    volume[50..52].copy_from_slice(&sum.wrapping_neg().to_le_bytes());
}

#[test]
fn the_same_file_guid_cannot_describe_two_active_files() {
    let mut image = reference!("notes.fv").to_vec();
    let file = reference!("notes.ffs");
    image[128..128 + file.len()].copy_from_slice(file);
    malformed(&image, "duplicate file GUID");

    // Padding files have no identity and can share a GUID.
    for at in [72, 128] {
        image[at + 18] = 0xf0;
        image[at + 16] = 0;
        image[at + 16] = sum(&image[at..at + 23])
            .wrapping_sub(image[at + 17])
            .wrapping_neg();
    }
    let file = TempArchive::new(&image);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(doc.entries.len(), 3);
    assert_eq!(
        bytes(&doc, "Files/002/File.ffs"),
        &image[128..128 + reference!("notes.ffs").len()]
    );
}

#[test]
fn a_revision_two_ffs3_volume_with_zero_erase_polarity_preserves_raw_data() {
    let mut image = reference!("notes.fv").to_vec();
    image[16..32].copy_from_slice(&[
        0x7a, 0xc0, 0x73, 0x54, 0xcb, 0x3d, 0xca, 0x4d, 0xbd, 0x6f, 0x1e, 0x96, 0x89, 0xe7, 0x34,
        0x9a,
    ]);
    image[45] &= !8;
    image[95] = 7;
    let end = 72 + reference_size(&image);
    image[end..].fill(0);
    reevaluate_header(&mut image);
    let file = TempArchive::new(&image);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(
        bytes(&doc, &format!("{ROOT}/Data.bin")),
        b"A line of blue text.\n"
    );
    assert!(
        doc.session
            .metadata_properties(None)
            .format_details
            .iter()
            .any(|d| d.label == "File system" && d.value == "FFS3")
    );
}

#[test]
fn siblings_cannot_each_spend_the_whole_decoded_section_budget() {
    let image = reference!("nested.fv");
    let guided = &image[124..72 + reference_size(image)];
    let mut sections = guided.to_vec();
    sections.resize(guided.len().next_multiple_of(4), 0);
    sections.extend(guided);
    let file = TempArchive::new(&fixture_with_sections(&sections));
    let limits = ArchiveLimits {
        max_metadata_bytes: 4096 + 64 + 500,
        ..Default::default()
    };
    assert!(
        matches!(read(&file,&limits),Err(ArchiveError::LimitExceeded(s)) if s.contains("decoded section bytes"))
    );
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(
        bytes(&doc, "Files/001/Sections/002/Decoded/001/Data.bin"),
        b"Archive section\n".repeat(20)
    );
}
