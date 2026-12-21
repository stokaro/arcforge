//! Decoded copies for file managers are bounded and owned by one open archive.

use super::*;
use std::sync::Arc;

fn cache(file: &TempArchive, max_files: usize, max_bytes: u64) -> DecodedCache {
    DecodedCache::new(
        Arc::new(file.open()),
        CacheLimits {
            max_files,
            max_bytes,
        },
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

fn input() -> TempArchive {
    TempArchive::new(
        &zip_fixture(
            &[
                EntryFixture::deflated(b"one", b"01234"),
                EntryFixture::deflated(b"two", b"56789"),
                EntryFixture::deflated(b"three", b"abcde"),
                EntryFixture::deflated(b"oversize", b"too much data"),
                EntryFixture::deflated(b"empty", b""),
            ],
            b"",
        )
        .bytes,
    )
}

#[test]
fn reuse_a_checked_copy_and_evict_only_the_least_recently_read_file() {
    let file = input();
    let mut store = cache(&file, 4, 10);
    let cancel = CancellationToken::new();
    let limits = StreamLimits::default();
    let made = store
        .prepare(&[1, 0], &limits, &cancel, &mut |_| {})
        .unwrap();
    assert_eq!((made.entries, made.bytes_written), (2, 10));
    let no_read = StreamLimits {
        max_read_bytes: 0,
        ..limits.clone()
    };
    let hit = store
        .prepare(&[0], &no_read, &cancel, &mut |_| {
            panic!("a hit must not decode")
        })
        .unwrap();
    assert_eq!(hit, StreamTotals::default());
    let first = store.member(0, &cancel).unwrap().unwrap();
    assert_eq!(first.integrity(), PreviewRangeIntegrity::Verified);
    assert_eq!(
        first
            .read_at(2, 20, &ArchiveLimits::default(), &cancel)
            .unwrap(),
        b"234"
    );
    store.prepare(&[2], &limits, &cancel, &mut |_| {}).unwrap();
    assert_eq!((store.files(), store.bytes()), (2, 10));
    assert!(store.member(1, &cancel).unwrap().is_none());
    assert!(store.member(0, &cancel).unwrap().is_some());
    assert!(store.member(2, &cancel).unwrap().is_some());
    store.clear();
    assert_eq!((store.files(), store.bytes()), (0, 0));
    assert!(store.member(0, &cancel).unwrap().is_none());
}

#[test]
fn empty_copies_consume_a_slot_and_a_batch_protects_its_hits() {
    let file = input();
    let mut store = cache(&file, 2, 100);
    let token = CancellationToken::new();
    let mut prepare = |batch: &[EntryId]| {
        store
            .prepare(batch, &StreamLimits::default(), &token, &mut |_| {})
            .unwrap()
    };
    prepare(&[0, 1]);
    let again = prepare(&[0, 4]);
    assert_eq!((again.entries, again.bytes_written), (1, 0));
    assert!(store.member(0, &token).unwrap().is_some());
    assert!(store.member(1, &token).unwrap().is_none());
    assert_eq!(store.member(4, &token).unwrap().unwrap().size(), 0);
    assert_eq!((store.files(), store.bytes()), (2, 5));
}

#[test]
fn impossible_batches_cannot_displace_a_previous_member_or_start_a_decoder() {
    let file = input();
    let mut store = cache(&file, 3, 10);
    let token = CancellationToken::new();
    let limits = StreamLimits::default();
    store.prepare(&[0], &limits, &token, &mut |_| {}).unwrap();
    assert!(matches!(
        store.member(EntryId::MAX, &token),
        Err(ArchiveError::EntryNotFound(EntryId::MAX))
    ));
    for ids in [&[3][..], &[0, 1, 2], &[0, 1, 2, 4], &[EntryId::MAX]] {
        assert!(
            store
                .prepare(ids, &limits, &token, &mut |_| panic!("must not start"))
                .is_err()
        );
        assert_eq!((store.files(), store.bytes()), (1, 5));
        assert!(store.member(0, &token).unwrap().is_some());
    }
    for restricted in [
        StreamLimits {
            max_entries: 0,
            ..limits.clone()
        },
        StreamLimits {
            max_entry_bytes: 4,
            ..limits.clone()
        },
        StreamLimits {
            max_total_bytes: 4,
            ..limits.clone()
        },
        StreamLimits {
            operation_timeout: Duration::ZERO,
            ..limits.clone()
        },
    ] {
        assert!(matches!(
            store.prepare(&[0], &restricted, &token, &mut |_| {}),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
    assert_eq!(store.files(), 1);
}

#[test]
fn a_bad_crc_or_cancellation_exposes_no_partial_batch() {
    let mut fixture = zip_fixture(
        &[
            EntryFixture::deflated(b"one", b"first"),
            EntryFixture::stored(b"two", b"second"),
        ],
        b"",
    );
    fixture.bytes[fixture.data_offsets[1]] ^= 0x20;
    let file = TempArchive::new(&fixture.bytes);
    let mut store = cache(&file, 2, 11);
    let token = CancellationToken::new();
    let limits = StreamLimits::default();
    assert!(matches!(
        store.prepare(&[0, 1], &limits, &token, &mut |_| {}),
        Err(ArchiveError::InvalidArchive(_))
    ));
    assert_eq!((store.files(), store.bytes()), (0, 0));
    assert!(store.member(0, &token).unwrap().is_none());
    let stopped = CancellationToken::new();
    assert_eq!(
        store.prepare(&[0], &limits, &stopped, &mut |_| stopped.cancel()),
        Err(ArchiveError::Cancelled)
    );
    assert_eq!(store.files(), 0);
    store.prepare(&[0], &limits, &token, &mut |_| {}).unwrap();
    assert_eq!(
        store.member(0, &stopped).unwrap_err(),
        ArchiveError::Cancelled
    );
    assert_eq!(
        store.prepare(&[0], &limits, &stopped, &mut |_| {}),
        Err(ArchiveError::Cancelled)
    );
}

#[test]
fn replacing_the_archive_invalidates_both_a_hit_and_a_borrowed_range() {
    let file = input();
    let mut store = cache(&file, 2, 10);
    let token = CancellationToken::new();
    let limits = StreamLimits::default();
    store.prepare(&[0], &limits, &token, &mut |_| {}).unwrap();
    let reads = store.direct_reads().clone();
    reads.check_source().unwrap();
    let held = store.member(0, &token).unwrap().unwrap();
    let original = file.directory.join("old.zip");
    fs::rename(&file.path, &original).unwrap();
    fs::copy(&original, &file.path).unwrap();
    assert_eq!(reads.check_source(), Err(ArchiveError::SourceChanged));
    assert_eq!(
        held.read_at(0, 1, &ArchiveLimits::default(), &token),
        Err(ArchiveError::SourceChanged)
    );
    assert_eq!(
        store.member(0, &token).unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert_eq!(
        store.prepare(&[0], &limits, &token, &mut |_| {}),
        Err(ArchiveError::SourceChanged)
    );
}

#[test]
fn preparing_one_deflated_file_does_not_read_the_whole_zip_again() {
    let entries: Vec<_> = (0..2048)
        .map(|id| EntryFixture::deflated(format!("many/{id}").as_bytes(), b"small"))
        .collect();
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let mut store = cache(&file, 2, 10);
    let token = CancellationToken::new();
    let small = StreamLimits {
        max_read_bytes: 4096,
        max_entries: 1,
        ..StreamLimits::default()
    };
    let copied = store.prepare(&[2047], &small, &token, &mut |_| {}).unwrap();
    assert!(copied.bytes_read <= 4096);
    assert_eq!(
        store
            .member(2047, &token)
            .unwrap()
            .unwrap()
            .read_at(0, 12, &ArchiveLimits::default(), &token)
            .unwrap(),
        b"small"
    );
}

#[test]
fn the_private_file_and_its_directory_leave_with_the_cache_entry() {
    let source = input();
    let mut store = cache(&source, 1, 5);
    let cancel = CancellationToken::new();
    let fetch = |cache: &mut DecodedCache, id| {
        cache
            .prepare(&[id], &StreamLimits::default(), &cancel, &mut |_| {})
            .unwrap();
        let member = cache.member(id, &cancel).unwrap().unwrap();
        let path = member.verified_copy_path().unwrap().to_path_buf();
        assert_eq!(path.file_name().unwrap(), "payload");
        assert_eq!(
            fs::read(&path).unwrap(),
            member
                .read_at(0, 5, &ArchiveLimits::default(), &cancel)
                .unwrap()
        );
        path
    };
    let first = fetch(&mut store, 0);
    let next = fetch(&mut store, 1);
    assert!(!first.parent().unwrap().exists());
    store.clear();
    assert!(!next.parent().unwrap().exists());
    let last = fetch(&mut store, 2);
    drop(store);
    assert!(!last.parent().unwrap().exists());
}

#[test]
fn a_damaged_private_copy_is_never_returned_to_a_reader() {
    let source = input();
    let mut store = cache(&source, 2, 10);
    let cancel = CancellationToken::new();
    store
        .prepare(&[0], &StreamLimits::default(), &cancel, &mut |_| {})
        .unwrap();
    let reader = store.member(0, &cancel).unwrap().unwrap();
    let private = reader.verified_copy_path().unwrap();
    fs::write(private, b"cut").unwrap();
    assert_eq!(
        reader.read_at(0, 5, &ArchiveLimits::default(), &cancel),
        Err(ArchiveError::SourceChanged)
    );
    for requested in [&[0][..], &[0, 1]] {
        assert_eq!(
            store.prepare(requested, &StreamLimits::default(), &cancel, &mut |_| {}),
            Err(ArchiveError::SourceChanged)
        );
        assert!(store.member(1, &cancel).unwrap().is_none());
    }
}

#[test]
fn directories_encrypted_files_and_repeated_ordinals_are_not_cached() {
    let mut encrypted = EntryFixture::stored(b"secret", b"unavailable");
    encrypted.flags = 1;
    let file = TempArchive::new(
        &zip_fixture(
            &[
                EntryFixture::stored(b"folder/", b""),
                encrypted,
                EntryFixture::stored(b"plain", b"data"),
            ],
            b"",
        )
        .bytes,
    );
    let cancel = CancellationToken::new();
    let mut store = cache(&file, 4, 50);
    for ids in [&[0][..], &[1], &[2, 2]] {
        assert!(
            store
                .prepare(ids, &StreamLimits::default(), &cancel, &mut |_| panic!(
                    "must not decode"
                ))
                .is_err()
        );
        assert_eq!(store.files(), 0);
    }
    for (count, bytes) in [(0, 50), (5, 0)] {
        let mut disabled = cache(&file, count, bytes);
        assert!(matches!(
            disabled.prepare(&[2], &StreamLimits::default(), &cancel, &mut |_| {}),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert_eq!(disabled.files(), 0);
    }
}

#[test]
fn a_group_is_bound_to_the_exact_archive_session() {
    let file = input();
    let first = file.open();
    let second = file.open();
    let cancel = CancellationToken::new();
    let reads = first
        .positioned_reads(&ArchiveLimits::default(), &cancel)
        .unwrap();
    assert!(matches!(
        second
            .session
            .begin_positioned_stream(&reads, &StreamLimits::default(), &cancel),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn a_hit_changed_during_decode_aborts_the_whole_group() {
    let source = input();
    let mut store = cache(&source, 2, 10);
    let cancel = CancellationToken::new();
    let limits = StreamLimits::default();
    store.prepare(&[0], &limits, &cancel, &mut |_| {}).unwrap();
    let path = store
        .member(0, &cancel)
        .unwrap()
        .unwrap()
        .verified_copy_path()
        .unwrap()
        .to_owned();
    let result = store.prepare(&[0, 1], &limits, &cancel, &mut |_| {
        fs::write(&path, b"cut").unwrap();
    });
    assert_eq!(result, Err(ArchiveError::SourceChanged));
    assert!(store.member(1, &cancel).unwrap().is_none());
}

#[test]
fn debug_output_omits_the_source_and_the_private_file() {
    let source = input();
    let mut store = cache(&source, 2, 10);
    let token = CancellationToken::new();
    store
        .prepare(&[0], &StreamLimits::default(), &token, &mut |_| {})
        .unwrap();
    let private = store
        .member(0, &token)
        .unwrap()
        .unwrap()
        .verified_copy_path()
        .unwrap()
        .to_owned();
    let rendered = format!("{store:?}");
    assert!(!rendered.contains(&format!("{private:?}")));
    assert!(!rendered.contains(&format!("{:?}", source.path)));
    assert!(rendered.contains("bytes: 5"));
}

#[test]
fn direct_reads_from_a_cache_outlive_the_decoded_copies() {
    let source = TempArchive::new(
        &zip_fixture(
            &[
                EntryFixture::deflated(b"compressed", b"first"),
                EntryFixture::stored(b"plain", b"second"),
            ],
            b"",
        )
        .bytes,
    );
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits::default();
    let mut store = cache(&source, 1, 5);
    let reads = store.direct_reads().clone();
    store
        .prepare(&[0], &StreamLimits::default(), &cancel, &mut |_| {})
        .unwrap();
    drop(store);
    assert!(reads.open(0, &limits, &cancel).unwrap().is_none());
    let plain = reads.open(1, &limits, &cancel).unwrap().unwrap();
    assert_eq!(plain.read_at(1, 4, &limits, &cancel).unwrap(), b"econ");
}

#[test]
fn a_folder_releases_the_listing_without_losing_member_and_source_checks() {
    let mut locked = EntryFixture::stored(b"a/locked", b"unavailable");
    locked.flags = 1;
    let input = TempArchive::new(
        &zip_fixture(
            &[
                EntryFixture::stored(b"a/", b""),
                locked,
                EntryFixture::deflated(b"a/name", b"first"),
                EntryFixture::deflated(b"a/name", b"other"),
                EntryFixture::stored(b"plain", b"01234"),
                EntryFixture::deflated(b"empty", b""),
            ],
            b"",
        )
        .bytes,
    );
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits::default();
    let stream = StreamLimits::default();
    let mut folder = DecodedCache::for_folder(
        input.open(),
        CacheLimits {
            max_files: 2,
            max_bytes: 10,
        },
        &limits,
        &cancel,
    )
    .unwrap();
    let mut shared = cache(&input, 2, 10);
    for id in [0, 1, 6, u64::MAX] {
        let refuse = |cache: &mut DecodedCache| {
            cache
                .prepare(&[id], &stream, &cancel, &mut |_| {
                    panic!("unexpected decode")
                })
                .unwrap_err()
        };
        assert_eq!(refuse(&mut folder), refuse(&mut shared));
    }
    folder
        .prepare(&[2, 3], &stream, &cancel, &mut |_| {})
        .unwrap();
    for (id, want) in [(2, b"first"), (3, b"other")] {
        assert_eq!(
            folder.read_at(id, 0, 8, &limits, &cancel).unwrap().unwrap(),
            want
        );
    }
    folder.prepare(&[5], &stream, &cancel, &mut |_| {}).unwrap();
    assert_eq!(folder.read_at(2, 0, 1, &limits, &cancel), Ok(None));
    assert_eq!(folder.read_at(5, 0, 1, &limits, &cancel), Ok(Some(vec![])));
    let direct = folder
        .direct_reads()
        .open(4, &limits, &cancel)
        .unwrap()
        .unwrap();
    assert_eq!(direct.read_at(2, 2, &limits, &cancel).unwrap(), b"23");
    let previous = input.directory.join("old.zip");
    fs::rename(&input.path, &previous).unwrap();
    fs::copy(previous, &input.path).unwrap();
    assert_eq!(
        folder.read_at(3, 0, 4, &limits, &cancel),
        Err(ArchiveError::SourceChanged)
    );
    assert_eq!(
        direct.read_at(0, 1, &limits, &cancel),
        Err(ArchiveError::SourceChanged)
    );
}

#[test]
fn a_folder_reopens_stored_and_deflated_entries_at_their_checked_local_offsets() {
    // Repeated names with different local extra fields and both forms of
    // data descriptor must keep their own offsets after the list is gone.
    let first = b"first".repeat(40_000);
    let second = b"second".repeat(35_000);
    let mut stored = EntryFixture::stored(b"same", &first);
    stored.local_extra = Some(vec![0xca, 0xfe, 2, 0, 7, 9]);
    stored.descriptor = Some(false);
    let mut deflated = EntryFixture::deflated(b"same", &second);
    deflated.local_extra = Some(vec![0xca, 0xfe, 1, 0, 42]);
    deflated.comment = b"second member".to_vec();
    deflated.descriptor = Some(true);
    let mut bad = EntryFixture::deflated(b"same", &second);
    bad.data[200_000] ^= 0x20; // ZIP records a different checksum for the same length.
    let file = TempArchive::new(&zip_fixture(&[stored, deflated, bad], b"").bytes);
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits::default();
    let mut cache = DecodedCache::for_folder(
        file.open(),
        CacheLimits {
            max_files: 1,
            max_bytes: second.len() as u64,
        },
        &limits,
        &cancel,
    )
    .unwrap();
    let stream = StreamLimits::default();
    for (id, want) in [(1, &second), (0, &first), (1, &second)] {
        cache.prepare(&[id], &stream, &cancel, &mut |_| {}).unwrap();
        assert_eq!(
            cache
                .read_at(id, 199_993, 12, &limits, &cancel)
                .unwrap()
                .unwrap(),
            &want[199_993..want.len().min(200_005)]
        );
    }
    assert!(matches!(
        cache.prepare(&[2], &stream, &cancel, &mut |_| {}),
        Err(ArchiveError::InvalidArchive(_))
    ));
    assert!(cache.member(2, &cancel).unwrap().is_none());
}
