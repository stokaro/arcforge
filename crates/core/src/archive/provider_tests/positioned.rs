//! Public range reads use one metadata check per session and local work per member.

use super::*;

#[test]
fn a_large_directory_is_checked_once_not_for_each_small_member() {
    let count = 2048;
    let entries: Vec<_> = (0..count)
        .map(|n| EntryFixture::stored(format!("many/{n}.txt").as_bytes(), n.to_string().as_bytes()))
        .collect();
    let fixture = zip_fixture(&entries, b"");
    let file = TempArchive::new(&fixture.bytes);
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits::default();
    let small = ArchiveLimits {
        max_read_bytes: 4096,
        ..limits.clone()
    };
    let snapshot = file.open();
    assert!(matches!(
        snapshot.positioned_reads(&small, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let session = snapshot.positioned_reads(&limits, &cancel).unwrap();
    drop(snapshot);
    for id in [count - 1, 0, count / 2, 1, count - 2] {
        let reader = session.open(id, &small, &cancel).unwrap().unwrap();
        assert_eq!(reader.entry_id(), id);
        assert_eq!(reader.size(), id.to_string().len() as u64);
        assert_eq!(
            reader.read_at(0, 64, &small, &cancel).unwrap(),
            id.to_string().as_bytes()
        );
    }
    assert!(matches!(
        session.open(count, &small, &cancel),
        Err(ArchiveError::EntryNotFound(_))
    ));
}

#[test]
fn direct_reads_are_positioned_clipped_cancelable_and_still_check_eof() {
    let data: Vec<u8> = (0..256 * 1024).map(|i| (i % 251) as u8).collect();
    let mut entry = EntryFixture::stored(b"data", &data);
    entry.descriptor = Some(true);
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits::default();
    let stopped = CancellationToken::new();
    stopped.cancel();
    let snapshot = file.open();
    assert!(matches!(
        snapshot.positioned_reads(&limits, &stopped),
        Err(ArchiveError::Cancelled)
    ));
    let session = snapshot.positioned_reads(&limits, &cancel).unwrap();
    assert!(matches!(
        session.open(0, &limits, &stopped),
        Err(ArchiveError::Cancelled)
    ));
    let reader = session.open(0, &limits, &cancel).unwrap().unwrap();
    assert_eq!(reader.integrity(), PreviewRangeIntegrity::Partial);
    let tiny = ArchiveLimits {
        max_read_bytes: 4,
        ..limits.clone()
    };
    let tail = data.len() as u64 - 4;
    assert_eq!(
        reader.read_at(tail, usize::MAX, &tiny, &cancel).unwrap(),
        &data[data.len() - 4..]
    );
    assert!(matches!(
        reader.read_at(7, 5, &tiny, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(reader.read_at(7, 4, &tiny, &cancel).unwrap(), &data[7..11]);
    assert!(reader.read_at(7, 0, &tiny, &cancel).unwrap().is_empty());
    assert!(
        reader
            .read_at(u64::MAX, usize::MAX, &tiny, &cancel)
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        reader.read_at(0, 1, &limits, &stopped),
        Err(ArchiveError::Cancelled)
    ));
    assert_eq!(
        reader.read_at(0, usize::MAX, &limits, &cancel).unwrap(),
        &data[..128 * 1024]
    );
    std::thread::scope(|scope| {
        for start in [0, 523, 32768, 123456] {
            let (data, reader, limits, cancel) = (&data, &reader, &limits, &cancel);
            scope.spawn(move || {
                assert_eq!(
                    reader.read_at(start as u64, 37, limits, cancel).unwrap(),
                    &data[start..start + 37]
                );
            });
        }
    });
    fs::rename(&file.path, file.directory.join("previous.zip")).unwrap();
    fs::write(&file.path, &fixture.bytes).unwrap();
    assert!(matches!(
        session.open(0, &limits, &cancel),
        Err(ArchiveError::SourceChanged)
    ));
    assert_eq!(
        reader.read_at(tail, 1, &limits, &cancel),
        Err(ArchiveError::SourceChanged)
    );
    assert_eq!(
        reader.read_at(u64::MAX, 1, &limits, &cancel),
        Err(ArchiveError::SourceChanged)
    );
}

#[test]
fn no_direct_path_is_distinct_from_an_invalid_member_or_expired_budget() {
    let fixture = zip_fixture(
        &[EntryFixture::deflated(b"compressed", b"compressed content")],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let cancel = CancellationToken::new();
    let normal = ArchiveLimits::default();
    let session = snapshot.positioned_reads(&normal, &cancel).unwrap();
    assert!(session.open(0, &normal, &cancel).unwrap().is_none());
    let expired = ArchiveLimits {
        operation_timeout: Duration::ZERO,
        ..normal.clone()
    };
    assert!(matches!(
        session.open(0, &expired, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert!(matches!(
        session.open(u64::MAX, &normal, &cancel),
        Err(ArchiveError::EntryNotFound(_))
    ));
}

#[test]
fn the_listing_and_one_member_have_separate_entry_budgets() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"a", b"first"),
            EntryFixture::stored(b"b", b"last"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let cancel = CancellationToken::new();
    let snapshot = file.open();
    let all = ArchiveLimits::default();
    let one = ArchiveLimits {
        max_entries: 1,
        ..all.clone()
    };
    let none = ArchiveLimits {
        max_entries: 0,
        ..all.clone()
    };
    assert!(matches!(
        snapshot.positioned_reads(&one, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let session = snapshot.positioned_reads(&all, &cancel).unwrap();
    assert!(matches!(
        session.open(1, &none, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let reader = session.open(1, &one, &cancel).unwrap().unwrap();
    assert!(matches!(
        reader.read_at(1, 1, &none, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(reader.read_at(1, 1, &one, &cancel).unwrap(), b"a");
}

#[test]
fn a_replaced_zip_does_not_report_even_a_deflated_file_as_available_for_fallback() {
    let fixture = zip_fixture(
        &[EntryFixture::deflated(b"file", b"compressed content")],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits::default();
    let reads = file.open().positioned_reads(&limits, &cancel).unwrap();
    assert!(reads.open(0, &limits, &cancel).unwrap().is_none());
    fs::rename(&file.path, file.directory.join("previous.zip")).unwrap();
    fs::write(&file.path, &fixture.bytes).unwrap();
    assert_eq!(
        reads.open(0, &limits, &cancel).unwrap_err(),
        ArchiveError::SourceChanged
    );
}

#[test]
fn an_unreadable_zip_member_is_an_error_not_an_offer_to_decode_it() {
    let mut entry = EntryFixture::stored(b"picture", b"unknown method");
    entry.method = 96;
    let file = TempArchive::new(&zip_fixture(&[entry], b"").bytes);
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits::default();
    let reads = file.open().positioned_reads(&limits, &cancel).unwrap();
    assert!(matches!(
        reads.open(0, &limits, &cancel),
        Err(ArchiveError::Unsupported(_))
    ));
}
