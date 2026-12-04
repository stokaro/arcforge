use super::*;

fn solid_fixture() -> TempArchive {
    let hex: String = include_str!("../../../../../tests/fixtures/7zip-26.06-solid.hex")
        .split_whitespace()
        .collect();
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    TempArchive::new(&bytes)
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
