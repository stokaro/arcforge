//! The provider-neutral entry model and snapshot-scoped entry references (#42).

use super::*;

fn record(listing: &ContainerListing, id: EntryId) -> &ContainerEntry {
    listing
        .entries
        .iter()
        .find(|entry| entry.id == ContainerId::Record(id))
        .unwrap()
}

#[test]
fn references_survive_reinterpretation_and_expire_with_a_new_snapshot() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"\x80.txt", b"one"),
            EntryFixture::stored(b"\x80.txt", b"two"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let reference = snapshot.entry_ref(1).unwrap();
    assert!(snapshot.entry_ref(2).is_none());

    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Cp866),
            recovery: false,
            representation: None,
        },
        ..FilenamePolicy::default()
    };
    let changed = reinterpret(&snapshot, &policy, &CancellationToken::new()).unwrap();
    let entry = changed.resolve(&reference).unwrap();
    assert_eq!(entry.id, 1);
    assert_eq!(entry.name.display, "А.txt");
    assert_eq!(entry.raw_name_hex, snapshot.entries[1].raw_name_hex);

    // Reopening the same bytes is a new snapshot; the old reference names
    // nothing in it rather than whatever record now has ID 1.
    let reopened = file.open();
    assert_eq!(
        reopened.resolve(&reference).unwrap_err(),
        ArchiveError::StaleEntryReference(1)
    );
    let foreign = EntryRef {
        metadata_revision: "0".repeat(64),
        ..reopened.entry_ref(1).unwrap()
    };
    assert_eq!(
        reopened.resolve(&foreign).unwrap_err(),
        ArchiveError::StaleEntryReference(1)
    );
}

#[test]
fn listing_infers_explicit_synthetic_folders_and_keeps_duplicates() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"docs/", b""),
            EntryFixture::stored(b"docs/a/b.txt", b"payload"),
            EntryFixture::stored(b"docs/", b""),
            EntryFixture::stored(b"top.txt", b"x"),
            EntryFixture::stored(b"\xff\xfe-invalid", b"raw"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let listing = container_listing(&snapshot);
    assert_eq!(listing.scope.snapshot, snapshot.id);
    assert_eq!(listing.scope.format, "zip");
    assert_eq!(listing.scope.provider, "zip-rs");

    // Every record is listed with its own ID, the duplicate folder too.
    assert_eq!(
        listing
            .entries
            .iter()
            .filter(|entry| entry.origin == EntryOrigin::Recorded)
            .count(),
        5
    );
    let synthetic: Vec<_> = listing
        .entries
        .iter()
        .filter(|entry| entry.origin == EntryOrigin::SyntheticFolder)
        .collect();
    assert_eq!(synthetic.len(), 1);
    assert_eq!(synthetic[0].path.as_deref(), Some("docs/a"));
    assert_eq!(synthetic[0].id, ContainerId::Synthetic(0));
    // The first folder record is the parent; a synthetic entry has no raw
    // name and no recorded sizes or checks.
    assert_eq!(synthetic[0].parent, Some(ContainerId::Record(0)));
    assert_eq!(synthetic[0].raw_name_hex, None);
    assert_eq!(synthetic[0].size, None);
    assert!(synthetic[0].checksums.is_empty());

    let file_entry = record(&listing, 1);
    assert_eq!(file_entry.parent, Some(ContainerId::Synthetic(0)));
    assert_eq!(file_entry.size, Some(7));
    assert_eq!(file_entry.packed_size, Some(7));
    assert_eq!(file_entry.codec.as_deref(), Some("stored"));
    assert_eq!(
        file_entry.checksums,
        [EntryChecksum::crc32(crc32fast::hash(b"payload"))]
    );
    assert_eq!(record(&listing, 2).parent, None);
    assert_eq!(record(&listing, 3).parent, None);
    // An unresolved name has no place until a name is chosen.
    let invalid = record(&listing, 4);
    assert_ne!(invalid.name_state, Some(NameState::Resolved));
    assert_eq!(invalid.path, None);
    assert_eq!(invalid.parent, None);
    assert_eq!(
        invalid.raw_name_hex.as_deref(),
        Some("fffe2d696e76616c6964")
    );
}

#[test]
fn unknown_facts_serialize_as_null_never_as_zero() {
    let facts = EntryFacts::default();
    let value = serde_json::to_value(&facts).unwrap();
    assert_eq!(value["size"], serde_json::Value::Null);
    assert_eq!(value["packed_size"], serde_json::Value::Null);
    assert_eq!(value["checksums"], serde_json::json!([]));
}

#[test]
fn provider_unavailable_and_wrong_password_are_their_own_open_failures() {
    let file = TempArchive::new(b"not relevant");
    let unavailable = diagnose_open(
        &file.path,
        &ArchiveError::ProviderUnavailable {
            provider: "fixture".into(),
            reason: "the fixture codec failed its self-check. Install ArcForge again".into(),
        },
    );
    assert_eq!(unavailable.failure.exit_code(), 13);
    // Sentences, without the provider's ID or a doubled period.
    assert_eq!(
        unavailable.failure.explanation(),
        "the fixture codec failed its self-check. Install ArcForge again. The file itself was not judged."
    );
    let password = diagnose_open(
        &file.path,
        &ArchiveError::WrongPassword {
            entry_id: None,
            evidence: crate::archive::PasswordEvidence::CheckValue,
        },
    );
    assert_eq!(
        password.failure,
        OpenFailure::WrongPassword {
            evidence: crate::archive::PasswordEvidence::CheckValue
        }
    );
    assert_eq!(password.failure.exit_code(), 14);
    // Neither is a limit, corrupt input or an unsupported format.
    let limit = diagnose_open(&file.path, &ArchiveError::LimitExceeded("read".into()));
    assert_eq!(limit.failure.exit_code(), 4);
    for failure in [&unavailable.failure, &password.failure] {
        assert!(!matches!(
            failure,
            OpenFailure::Damaged { .. } | OpenFailure::UnsupportedFormat { .. }
        ));
    }
}

#[test]
fn names_that_are_not_plain_relative_paths_get_no_folder() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"../escape.txt", b"1"),
            EntryFixture::stored(b"/etc/passwd", b"2"),
            EntryFixture::stored(b"a//b.txt", b"3"),
            EntryFixture::stored(b"a/./c.txt", b"4"),
            EntryFixture::stored(b"same", b"file"),
            EntryFixture::stored(b"same/child.txt", b"5"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let listing = container_listing(&snapshot);
    for id in 0..4 {
        let entry = record(&listing, id);
        assert_eq!(entry.path, None, "{entry:?}");
        assert_eq!(entry.parent, None, "{entry:?}");
        if entry.name_state == Some(NameState::Resolved) {
            assert!(!entry.warnings.is_empty(), "{entry:?}");
        }
    }
    let synthetic: Vec<_> = listing
        .entries
        .iter()
        .filter(|entry| entry.origin == EntryOrigin::SyntheticFolder)
        .collect();
    // Only "same" is inferred; nothing for "..", "/etc", "a/" or "a/.".
    assert_eq!(synthetic.len(), 1, "{synthetic:?}");
    assert_eq!(synthetic[0].path.as_deref(), Some("same"));
    assert_eq!(
        synthetic[0].warnings,
        ["A file record has the same path as this inferred folder."]
    );
    assert_eq!(record(&listing, 5).parent, Some(synthetic[0].id));
}

#[test]
fn unrecorded_sizes_and_checks_stay_unknown_in_properties_and_totals() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"known.txt", b"12345"),
            EntryFixture::stored(b"unknown.txt", b"678"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let mut snapshot = file.open();
    // What a stream format reports when its header has no sizes or CRC.
    snapshot.entries[1].container = EntryFacts::default();
    let unknown = &snapshot.entries[1];
    assert_eq!(unknown.recorded_size(), None);
    assert_eq!(unknown.recorded_crc32(), None);
    assert_eq!(snapshot.entries[0].recorded_size(), Some(5));

    let properties = entry_properties(&snapshot, unknown);
    assert_eq!(properties.size, None);
    assert_eq!(properties.compressed_size, None);
    assert_eq!(properties.stored_crc32, None);
    let json = serde_json::to_value(&properties).unwrap();
    assert_eq!(json["size"], serde_json::Value::Null);

    let totals = archive_properties(
        &snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
    .archive;
    assert_eq!(totals.original_bytes, 5, "the unknown entry adds nothing");
    assert_eq!(totals.unknown_sizes, 1);

    let listing = container_listing(&snapshot);
    assert_eq!(record(&listing, 1).size, None);
    assert!(record(&listing, 1).checksums.is_empty());
}
