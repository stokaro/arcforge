use super::*;

fn solid_fixture() -> TempArchive {
    fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.06-solid.hex"
    ))
}

fn fixture(source: &str) -> TempArchive {
    TempArchive::new(&fixture_bytes(source))
}

fn fixture_bytes(source: &str) -> Vec<u8> {
    let hex: String = source.split_whitespace().collect();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

#[test]
fn bcj_preview_charges_filter_lookahead_and_caps_the_solid_prefix() {
    let source = fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.06-bcj-x86.hex"
    ));
    let snapshot = source.open();
    let cancel = CancellationToken::new();
    let exact_member = ArchiveLimits {
        max_preview_bytes: 4093,
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        preview_entry_payload(&snapshot, 0, &exact_member, &cancel),
        Err(ArchiveError::LimitExceeded(ref limit)) if limit.contains("filter lookahead")
    ));
    let lookahead = ArchiveLimits {
        max_preview_bytes: 4097,
        ..exact_member
    };
    let first = preview_entry_payload(&snapshot, 0, &lookahead, &cancel).unwrap();
    assert_eq!(first.bytes.len(), 4093);
    assert!(first.crc32_verified);

    let exact_block = ArchiveLimits {
        max_preview_bytes: 4093 + 5009,
        ..lookahead
    };
    let second = preview_entry_payload(&snapshot, 1, &exact_block, &cancel).unwrap();
    assert_eq!(second.bytes.len(), 5009);
    assert!(second.crc32_verified);

    let stream_budget = StreamLimits {
        max_total_bytes: exact_block.max_preview_bytes,
        ..StreamLimits::default()
    };
    let mut stream = begin_stream(&snapshot, &stream_budget, &cancel).unwrap();
    stream
        .copy_entry(0, &mut std::io::sink(), &mut |_| {})
        .unwrap();
    stream
        .copy_entry(1, &mut std::io::sink(), &mut |_| {})
        .unwrap();
    assert_eq!(stream.finish().unwrap().bytes_written, 4093 + 5009);
}

#[test]
fn malformed_coder_input_counts_cannot_be_read_as_a_linear_chain() {
    let mut bytes = fixture_bytes(include_str!(
        "../../../../../tests/fixtures/7zip-26.06-bcj-x86.hex"
    ));
    let offset = 32 + u64::from_le_bytes(bytes[12..20].try_into().unwrap()) as usize;
    let header = &bytes[offset..];
    let original = [0x21, 0x21, 1, 3, 4, 3, 3, 1, 3];
    let start = header
        .windows(original.len())
        .position(|window| window == original)
        .unwrap();
    // Same methods, bind indices, and total number of input streams.
    // The codec declares zero inputs and the filter declares two.
    let changed = [0x31, 0x21, 0, 1, 1, 3, 0x14, 3, 3, 1, 3, 2, 1];
    bytes.splice(offset + start..offset + start + original.len(), changed);
    let header = &bytes[offset..];
    let header_size = header.len() as u64;
    let header_crc = crc32fast::hash(header);
    bytes[20..28].copy_from_slice(&header_size.to_le_bytes());
    bytes[28..32].copy_from_slice(&header_crc.to_le_bytes());
    let start_crc = crc32fast::hash(&bytes[12..32]);
    bytes[8..12].copy_from_slice(&start_crc.to_le_bytes());

    let source = TempArchive::new(&bytes);
    let snapshot = source.open();
    assert!(matches!(
        snapshot.check_entry(EntryAccess::Preview, 0),
        Err(ArchiveError::InvalidArchive(ref reason)) if reason.contains("one input stream")
    ));
}

#[test]
fn solid_preview_budgets_the_prefix_it_reads() {
    let source = solid_fixture();
    let snapshot = source.open();
    let limits = ArchiveLimits {
        max_preview_compressed_bytes: 40,
        ..ArchiveLimits::default()
    };
    let cancel = CancellationToken::new();
    let guide = preview_entry_payload(&snapshot, 3, &limits, &cancel).unwrap();
    assert_eq!(guide.text(), Some("ArcForge 7z reference fixture\n"));
    assert!(matches!(
        preview_entry_payload(&snapshot, 4, &limits, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));

    let limits = ArchiveLimits {
        max_preview_bytes: 45,
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        preview_entry_payload(&snapshot, 4, &limits, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

#[test]
fn consecutive_solid_members_share_one_decoded_prefix() {
    let source = solid_fixture();
    let snapshot = source.open();
    let limits = StreamLimits {
        max_total_bytes: 60,
        ..StreamLimits::default()
    };
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(&snapshot, &limits, &cancel).unwrap();
    stream
        .copy_entry(3, &mut std::io::sink(), &mut |_| {})
        .unwrap();
    stream
        .copy_entry(4, &mut std::io::sink(), &mut |_| {})
        .unwrap();
    let total = stream.finish().unwrap();
    assert_eq!(total.bytes_written, 60);
    assert_eq!(total.entries, 2);
}
