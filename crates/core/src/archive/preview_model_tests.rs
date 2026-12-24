//! Native preview contracts against byte-controlled ZIP fixtures.

use super::*;

fn model(snapshot: &ArchiveSnapshot) -> ArchivePreviewModel {
    build_archive_preview(
        snapshot,
        7,
        &PreviewModelLimits::default(),
        &CancellationToken::new(),
    )
}

fn entry_node(model: &ArchivePreviewModel, id: EntryId) -> &PreviewNode {
    model
        .nodes
        .iter()
        .find(|node| node.id == PreviewNodeId::Entry(id))
        .unwrap()
}

#[test]
fn preview_hierarchy_independent_scene_has_exact_columns_summary_and_hidden_toggle() {
    let hex: String = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/native-preview.hex"
    ))
    .split_whitespace()
    .collect();
    let bytes: Vec<u8> = hex
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    let file = TempArchive::new(&bytes);
    let result = model(&file.open());
    assert_eq!(result.state, PreviewState::Complete);
    let total = result.summary(true).archive.unwrap();
    assert_eq!(total.records, 8);
    assert_eq!(total.items, 11);
    assert_eq!(total.files, 6);
    assert_eq!(total.directory_records, 2);
    assert_eq!(total.inferred_directories, 3);
    assert_eq!(total.original_bytes, 43);
    assert_eq!(total.compressed_bytes, 43);
    let visible = result.summary(false).visible;
    assert_eq!(visible.records, 6);
    assert_eq!(visible.items, 7);
    assert_eq!(visible.original_bytes, 26);
    assert_eq!(entry_node(&result, 1).label, entry_node(&result, 2).label);
    assert_eq!(
        entry_node(&result, 1)
            .record
            .as_ref()
            .unwrap()
            .original_size,
        Some(6)
    );
    assert_eq!(
        entry_node(&result, 2)
            .record
            .as_ref()
            .unwrap()
            .original_size,
        Some(10)
    );
    assert_eq!(entry_node(&result, 3).label, "café.txt");
    assert_eq!(
        entry_node(&result, 3)
            .record
            .as_ref()
            .unwrap()
            .modified
            .as_deref(),
        Some("2024-01-02 03:04:06")
    );
    // A host formats the time in its own locale from the comparable form:
    // the MS-DOS time 2024-01-02 03:04:06, with no zone recorded.
    let time = entry_node(&result, 3)
        .record
        .as_ref()
        .unwrap()
        .modified_time;
    assert_eq!(time.dos_seconds, Some(1_704_164_646));
    assert_eq!(time.utc_seconds, None);
    assert_eq!(fs::read(&file.path).unwrap(), bytes);
}

#[test]
fn preview_hierarchy_retains_explicit_and_inferred_folders_without_counting_bytes_twice() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"Vacation Photos/Beach/photo.jpg", b"12345"),
            EntryFixture::stored(b"Vacation Photos/", b""),
            EntryFixture::stored(b"Vacation Photos/notes.txt", b"123"),
            EntryFixture::stored(b"empty/", b""),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let result = model(&snapshot);
    assert_eq!(result.state, PreviewState::Complete);
    let summary = result.summary(true);
    assert_eq!(summary.loaded.records, 4);
    assert_eq!(summary.loaded.items, 5);
    assert_eq!(summary.loaded.files, 2);
    assert_eq!(summary.loaded.directory_records, 2);
    assert_eq!(summary.loaded.inferred_directories, 1);
    assert_eq!(summary.archive.unwrap().original_bytes, 8);
    assert_eq!(entry_node(&result, 1).totals.unwrap().original_bytes, 8);
    let beach = result
        .nodes
        .iter()
        .find(|node| node.label == "Beach")
        .unwrap();
    assert_eq!(beach.totals.unwrap().original_bytes, 5);
    assert!(beach.record.is_none());
    assert_eq!(result.children(None, true).count(), 2);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
}

#[test]
fn preview_hierarchy_duplicate_directory_records_and_file_folder_collisions_keep_ids() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"same/child", b"123"),
            EntryFixture::stored(b"same/", b""),
            EntryFixture::stored(b"same/", b""),
            EntryFixture::stored(b"same", b"four"),
            EntryFixture::stored(b"same/child", b"56789"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let result = model(&file.open());
    assert_eq!(result.summary(true).loaded.records, 5);
    assert_eq!(result.summary(true).loaded.original_bytes, 12);
    assert_eq!(result.summary(true).loaded.inferred_directories, 0);
    assert_eq!(entry_node(&result, 1).children.len(), 2);
    assert!(entry_node(&result, 2).children.is_empty());
    assert_eq!(
        entry_node(&result, 3).record.as_ref().unwrap().kind,
        EntryKind::File
    );
    let ids: BTreeSet<_> = result
        .nodes
        .iter()
        .filter_map(|node| node.record.as_ref().map(|record| record.entry_id))
        .collect();
    assert_eq!(ids, BTreeSet::from([0, 1, 2, 3, 4]));
    assert_eq!(entry_node(&result, 1).totals.unwrap().original_bytes, 8);
}

#[test]
fn preview_hierarchy_does_not_merge_decoded_case_or_normalization_collisions() {
    let mut first = EntryFixture::stored(b"one", b"1");
    first.extra = unicode_path(&first.name, "same.txt");
    let mut second = EntryFixture::stored(b"two", b"2");
    second.extra = unicode_path(&second.name, "same.txt");
    let fixture = zip_fixture(
        &[
            first,
            second,
            EntryFixture::stored(b"Folder/a", b"3"),
            EntryFixture::stored(b"folder/a", b"4"),
            EntryFixture::stored("é/a".as_bytes(), b"5"),
            EntryFixture::stored("e\u{301}/a".as_bytes(), b"6"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_archive(
        &file.path,
        &FilenamePolicy {
            archive: FilenameChoice {
                encoding: Some(FilenameEncoding::Utf8),
                recovery: false,
                ..FilenameChoice::default()
            },
            ..FilenamePolicy::default()
        },
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let result = model(&snapshot);
    assert_eq!(result.summary(true).loaded.records, 6);
    assert_eq!(result.summary(true).loaded.inferred_directories, 4);
    assert_eq!(entry_node(&result, 0).label, entry_node(&result, 1).label);
    assert_ne!(entry_node(&result, 0).id, entry_node(&result, 1).id);
    assert_ne!(
        entry_node(&result, 0).record.as_ref().unwrap().raw_name_hex,
        entry_node(&result, 1).record.as_ref().unwrap().raw_name_hex
    );
}

#[test]
fn preview_hierarchy_hidden_toggle_changes_visibility_without_mutating_records_or_totals() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"visible.txt", b"12"),
            EntryFixture::stored(b".hidden/note.txt", b"345"),
            EntryFixture::stored(b"visible/.secret", b"6789"),
            EntryFixture::stored(b"__MACOSX/._visible.txt", b"0"),
            EntryFixture::stored(b"not.hidden", b"ab"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let result = model(&file.open());
    let before: Vec<_> = result.nodes.iter().map(|node| node.id.clone()).collect();
    let hidden = result.summary(false);
    let all = result.summary(true);
    assert_eq!(hidden.visible.records, 2);
    assert_eq!(hidden.visible.original_bytes, 4);
    assert_eq!(all.visible.records, 5);
    assert_eq!(all.visible.original_bytes, 12);
    assert_eq!(hidden.archive, all.archive);
    assert_eq!(result.children(None, false).count(), 3); // two files and visible inferred folder
    assert_eq!(result.children(None, true).count(), 5);
    assert_eq!(
        before,
        result
            .nodes
            .iter()
            .map(|node| node.id.clone())
            .collect::<Vec<_>>()
    );
    assert!(result.children(Some(usize::MAX), false).next().is_none());
}

#[test]
fn preview_hierarchy_invalid_names_remain_visible_with_evidence_and_no_invented_path() {
    let mut invalid = EntryFixture::stored(b"bad\xff/entry", b"1");
    invalid.flags = 1 << 11;
    let fixture = zip_fixture(
        &[
            invalid,
            EntryFixture::stored(b"../escape", b"2"),
            EntryFixture::stored(b"/absolute", b"3"),
            EntryFixture::stored(b"a//b", b"4"),
            EntryFixture::stored(b"line\nname", b"5"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let result = model(&file.open());
    assert_eq!(result.roots.len(), 5);
    assert_eq!(result.summary(true).loaded.inferred_directories, 0);
    for id in 0..4 {
        assert!(entry_node(&result, id).unstructured_path);
    }
    let invalid = entry_node(&result, 0).record.as_ref().unwrap();
    assert_eq!(invalid.name.state, NameState::Invalid);
    assert!(!invalid.name.diagnostics.is_empty());
    assert_eq!(invalid.raw_name_hex, hex(b"bad\xff/entry"));
    assert_eq!(entry_node(&result, 4).label, "line\\nname");
    assert_eq!(
        entry_node(&result, 4).record.as_ref().unwrap().name.display,
        "line\nname"
    );
}

#[test]
fn preview_hierarchy_decodes_shift_jis_backslash_continuation_before_hierarchy() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"\x95\x5c/file.txt", b"data")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_archive(
        &file.path,
        &FilenamePolicy {
            archive: FilenameChoice {
                encoding: Some(FilenameEncoding::ShiftJis),
                recovery: false,
                ..FilenameChoice::default()
            },
            ..FilenamePolicy::default()
        },
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let result = model(&snapshot);
    assert_eq!(result.nodes[result.roots[0]].label, "表");
    assert_eq!(entry_node(&result, 0).label, "file.txt");
    assert_eq!(
        entry_node(&result, 0)
            .record
            .as_ref()
            .unwrap()
            .name
            .provenance,
        NameProvenance::UserFallback
    );
}

#[test]
fn preview_hierarchy_known_zero_and_unknown_metadata_are_distinct() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"inferred/zero", b"")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let mut snapshot = file.open();
    snapshot.entries[0].modified = None;
    snapshot.entries[0].modified_time = ModifiedTime::default();
    let result = model(&snapshot);
    let record = entry_node(&result, 0).record.as_ref().unwrap();
    assert_eq!(record.original_size, Some(0));
    assert!(record.modified.is_none());
    assert_eq!(record.modified_time, ModifiedTime::default());
    let inferred = &result.nodes[result.roots[0]];
    assert!(inferred.record.is_none());
    assert_eq!(inferred.totals.unwrap().original_bytes, 0);
}

#[test]
fn preview_hierarchy_counts_unknown_original_and_packed_sizes_apart() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"a.txt", b"abc"),
            EntryFixture::stored(b"b.txt", b"defg"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let mut snapshot = file.open();
    // A compressed TAR records a member's size and no packed size; a gzip
    // stream records neither.
    snapshot.entries[0].container.packed_size = None;
    snapshot.entries[1].container.size = None;
    snapshot.entries[1].container.packed_size = None;
    let loaded = model(&snapshot).summary(true).loaded;
    assert_eq!(loaded.unknown_original_sizes, 1);
    assert_eq!(loaded.unknown_packed_sizes, 2);
    assert_eq!(loaded.original_bytes, 3, "a lower bound without b.txt");
    assert_eq!(loaded.compressed_bytes, 0);
}

#[test]
fn preview_hierarchy_metadata_complete_does_not_claim_payload_verification() {
    let mut encrypted = EntryFixture::stored(b"encrypted", b"data");
    encrypted.flags = 1;
    let mut unsupported = EntryFixture::stored(b"unsupported", b"data");
    unsupported.method = 99;
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"plain", b"data"),
            encrypted,
            unsupported,
            EntryFixture::stored(b"folder/", b""),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let result = model(&file.open());
    assert_eq!(result.state, PreviewState::Complete);
    assert_eq!(
        entry_node(&result, 0).record.as_ref().unwrap().payload,
        PreviewPayload::RequiresValidation
    );
    assert_eq!(
        entry_node(&result, 1).record.as_ref().unwrap().payload,
        PreviewPayload::Unavailable(PreviewFailure::PasswordRequired)
    );
    assert!(entry_node(&result, 1).record.as_ref().unwrap().encrypted);
    assert!(
        entry_node(&result, 1)
            .record
            .as_ref()
            .unwrap()
            .payload_diagnostic
            .as_ref()
            .unwrap()
            .contains("encrypted")
    );
    assert_eq!(
        entry_node(&result, 2).record.as_ref().unwrap().payload,
        PreviewPayload::Unavailable(PreviewFailure::Unsupported)
    );
    assert_eq!(
        entry_node(&result, 2)
            .record
            .as_ref()
            .unwrap()
            .compression_method,
        99
    );
    assert_eq!(
        entry_node(&result, 3).record.as_ref().unwrap().payload,
        PreviewPayload::NoFileContent
    );
}

#[derive(Debug)]
struct PreviewTestSession {
    reject: bool,
    cancel: Option<CancellationToken>,
}

impl ArchiveSession for PreviewTestSession {
    fn check_entry(&self, _access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        if id == 1
            && let Some(cancel) = &self.cancel
        {
            cancel.cancel();
        }
        if self.reject {
            Err(ArchiveError::Unsupported("理由".repeat(3000)))
        } else {
            Ok(())
        }
    }
}

#[test]
fn preview_hierarchy_uses_document_and_provider_checks_instead_of_zip_codec_guesses() {
    let mut entry = EntryFixture::stored(b"payload", b"data");
    entry.method = 99;
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let mut snapshot = file.open();
    snapshot.session = Arc::new(PreviewTestSession {
        reject: false,
        cancel: None,
    });
    snapshot.capabilities.provider = "test-provider".into();
    let result = model(&snapshot);
    assert_eq!(result.identity.as_ref().unwrap().provider, "test-provider");
    assert!(result.payload_preview_supported);
    assert_eq!(
        entry_node(&result, 0).record.as_ref().unwrap().payload,
        PreviewPayload::RequiresValidation
    );

    snapshot
        .capabilities
        .format
        .operations
        .retain(|operation| *operation != ArchiveCapability::Preview);
    let result = model(&snapshot);
    assert!(!result.payload_preview_supported);
    assert_eq!(
        entry_node(&result, 0).record.as_ref().unwrap().payload,
        PreviewPayload::Unavailable(PreviewFailure::Unsupported)
    );
}

#[test]
fn preview_hierarchy_bounds_provider_diagnostics_and_empty_diagnostic_overhead() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"entry", b"data")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let mut snapshot = file.open();
    snapshot.session = Arc::new(PreviewTestSession {
        reject: true,
        cancel: None,
    });
    let result = model(&snapshot);
    let diagnostic = entry_node(&result, 0)
        .record
        .as_ref()
        .unwrap()
        .payload_diagnostic
        .as_ref()
        .unwrap();
    assert!(diagnostic.len() <= 1024);
    assert!(diagnostic.ends_with('…'));
    snapshot.entries[0].warnings = vec![String::new(); 200];
    let result = build_archive_preview(
        &snapshot,
        0,
        &PreviewModelLimits {
            max_text_bytes: 4096,
            ..PreviewModelLimits::default()
        },
        &CancellationToken::new(),
    );
    assert_eq!(
        result.state,
        PreviewState::Unavailable(PreviewFailure::Limit(PreviewLimit::Text))
    );
    assert!(result.nodes.is_empty());
}

#[test]
fn preview_hierarchy_bounds_alternate_name_candidates_before_cloning() {
    let mut entry = EntryFixture::stored(b"short.txt", b"data");
    entry.flags = 1 << 11;
    entry.extra = unicode_path(&entry.name, &"a".repeat(8192));
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let mut snapshot = file.open();
    assert_eq!(snapshot.entries[0].name.display, "short.txt");
    let complete = model(&snapshot);
    assert_eq!(complete.state, PreviewState::Complete);
    assert_eq!(
        entry_node(&complete, 0)
            .record
            .as_ref()
            .unwrap()
            .name
            .candidates,
        snapshot.entries[0].name.candidates
    );
    for (limits, reason) in [
        (
            PreviewModelLimits {
                max_text_bytes: 4096,
                ..PreviewModelLimits::default()
            },
            PreviewLimit::Text,
        ),
        (
            PreviewModelLimits {
                max_work: 4096,
                ..PreviewModelLimits::default()
            },
            PreviewLimit::Work,
        ),
    ] {
        let result = build_archive_preview(&snapshot, 0, &limits, &CancellationToken::new());
        assert_eq!(
            result.state,
            PreviewState::Unavailable(PreviewFailure::Limit(reason))
        );
        assert!(result.nodes.is_empty());
    }

    // Other providers may expose many empty candidates; their vector still owns memory.
    let mut empty_candidate = snapshot.entries[0].name.candidates[0].clone();
    empty_candidate.display.clear();
    snapshot.entries[0].name.candidates = vec![empty_candidate; 256];
    let result = build_archive_preview(
        &snapshot,
        0,
        &PreviewModelLimits {
            max_text_bytes: 4096,
            ..PreviewModelLimits::default()
        },
        &CancellationToken::new(),
    );
    assert_eq!(
        result.state,
        PreviewState::Unavailable(PreviewFailure::Limit(PreviewLimit::Text))
    );
    assert!(result.nodes.is_empty());
}

#[test]
fn preview_hierarchy_cancellation_after_progress_preserves_a_labelled_partial_view() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"first", b"a"),
            EntryFixture::stored(b"second", b"b"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let mut snapshot = file.open();
    let cancel = CancellationToken::new();
    snapshot.session = Arc::new(PreviewTestSession {
        reject: false,
        cancel: Some(cancel.clone()),
    });
    let result = build_archive_preview(&snapshot, 0, &PreviewModelLimits::default(), &cancel);
    assert_eq!(
        result.state,
        PreviewState::Partial(PreviewFailure::Cancelled)
    );
    assert_eq!(result.summary(true).loaded.records, 1);
    assert_eq!(result.summary(true).snapshot_records, Some(2));
    assert!(result.summary(true).archive.is_none());
}

#[test]
fn preview_hierarchy_node_limit_keeps_a_complete_prefix_without_orphan_folders() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"one", b"a"),
            EntryFixture::stored(b"new/very/deep/two", b"bb"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let result = build_archive_preview(
        &file.open(),
        0,
        &PreviewModelLimits {
            max_nodes: 3,
            ..PreviewModelLimits::default()
        },
        &CancellationToken::new(),
    );
    assert_eq!(
        result.state,
        PreviewState::Partial(PreviewFailure::Limit(PreviewLimit::Nodes))
    );
    assert_eq!(result.nodes.len(), 1);
    assert_eq!(result.summary(true).snapshot_records, Some(2));
    assert_eq!(result.summary(true).loaded.original_bytes, 1);
    assert!(result.summary(true).archive.is_none());
    assert!(result.nodes[0].totals.is_none());
}

#[test]
fn preview_hierarchy_deep_and_wide_inputs_stop_at_explicit_limits() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"one", b"a"),
            EntryFixture::stored(b"a/b/c/d", b"b"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    for (limits, reason) in [
        (
            PreviewModelLimits {
                max_records: 1,
                ..PreviewModelLimits::default()
            },
            PreviewLimit::Records,
        ),
        (
            PreviewModelLimits {
                max_depth: 2,
                ..PreviewModelLimits::default()
            },
            PreviewLimit::Depth,
        ),
    ] {
        let result = build_archive_preview(&file.open(), 0, &limits, &CancellationToken::new());
        assert_eq!(
            result.state,
            PreviewState::Partial(PreviewFailure::Limit(reason))
        );
        assert_eq!(result.nodes.len(), 1);
    }
}

#[test]
fn preview_hierarchy_text_work_timeout_and_cancellation_are_bounded() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a/b", b"data")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    for (limits, reason) in [
        (
            PreviewModelLimits {
                max_text_bytes: 1,
                ..PreviewModelLimits::default()
            },
            PreviewLimit::Text,
        ),
        (
            PreviewModelLimits {
                max_work: 0,
                ..PreviewModelLimits::default()
            },
            PreviewLimit::Work,
        ),
        (
            PreviewModelLimits {
                timeout: Duration::ZERO,
                ..PreviewModelLimits::default()
            },
            PreviewLimit::Time,
        ),
    ] {
        let result = build_archive_preview(&snapshot, 0, &limits, &CancellationToken::new());
        assert_eq!(
            result.state,
            PreviewState::Unavailable(PreviewFailure::Limit(reason))
        );
        assert!(result.nodes.is_empty());
        assert!(result.summary(true).archive.is_none());
    }
    let cancel = CancellationToken::new();
    cancel.cancel();
    let result = build_archive_preview(&snapshot, 0, &PreviewModelLimits::default(), &cancel);
    assert_eq!(
        result.state,
        PreviewState::Unavailable(PreviewFailure::Cancelled)
    );
    assert!(result.nodes.is_empty());
}

#[test]
fn preview_hierarchy_totals_overflow_does_not_wrap_or_publish_a_false_total() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"one", b"a"),
            EntryFixture::stored(b"two", b"b"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let mut snapshot = file.open();
    snapshot.entries[0].container.size = Some(u64::MAX);
    let result = model(&snapshot);
    assert_eq!(
        result.state,
        PreviewState::Partial(PreviewFailure::Limit(PreviewLimit::Totals))
    );
    assert_eq!(result.nodes.len(), 1);
    assert_eq!(result.summary(true).loaded.original_bytes, u64::MAX);
    assert!(result.summary(true).archive.is_none());
}

#[test]
fn preview_hierarchy_identity_includes_host_generation_without_reopening_source() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a/file", b"data")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    fs::remove_file(&file.path).unwrap();
    let result = model(&snapshot);
    assert_eq!(result.state, PreviewState::Complete); // metadata projection only
    let identity = result.identity.as_ref().unwrap();
    assert_eq!(identity.snapshot_id, snapshot.id);
    assert_eq!(identity.metadata_revision, snapshot.metadata_revision);
    assert_eq!(identity.generation, 7);
    let next = build_archive_preview(
        &snapshot,
        8,
        &PreviewModelLimits::default(),
        &CancellationToken::new(),
    );
    assert_ne!(next.identity, result.identity);
    assert_eq!(
        next.nodes.iter().map(|n| &n.id).collect::<Vec<_>>(),
        result.nodes.iter().map(|n| &n.id).collect::<Vec<_>>()
    );
}

#[test]
fn preview_hierarchy_empty_loading_and_unavailable_states_never_invent_totals() {
    let fixture = zip_fixture(&[], b"");
    let file = TempArchive::new(&fixture.bytes);
    let result = model(&file.open());
    assert_eq!(result.state, PreviewState::Empty);
    assert_eq!(result.summary(true).archive, Some(PreviewCounts::default()));
    assert_eq!(ArchivePreviewModel::loading().state, PreviewState::Loading);
    assert!(
        ArchivePreviewModel::loading()
            .summary(true)
            .archive
            .is_none()
    );
    for reason in [
        PreviewFailure::Unsupported,
        PreviewFailure::PasswordRequired,
        PreviewFailure::Corrupt,
        PreviewFailure::SourceChanged,
        PreviewFailure::Unreadable,
        PreviewFailure::VolumesUnavailable,
    ] {
        let unavailable = ArchivePreviewModel::unavailable(reason);
        assert_eq!(unavailable.state, PreviewState::Unavailable(reason));
        assert!(unavailable.summary(true).snapshot_records.is_none());
        assert!(unavailable.summary(true).archive.is_none());
    }
    assert_eq!(
        PreviewFailure::from_archive_error(&ArchiveError::SourceChanged),
        PreviewFailure::SourceChanged
    );
    assert_eq!(
        PreviewFailure::from_archive_error(&ArchiveError::InvalidArchive("bad header".into())),
        PreviewFailure::Corrupt
    );
    // A missing or refused volume is not a damaged or unreadable archive:
    // the application can ask for the file.
    let missing = ArchiveError::MissingSidecar {
        kind: "volume 2".into(),
        reference: "set.part2.rar".into(),
        searched: vec!["/archives".into()],
        native: Box::new("set.part2.rar".into()),
    };
    let denied = ArchiveError::SidecarDenied {
        kind: "volume 2".into(),
        reference: "set.part2.rar".into(),
        reason: "it could not be opened: Operation not permitted".into(),
        selectable: true,
        native: Box::new("set.part2.rar".into()),
    };
    for error in [missing, denied] {
        assert_eq!(
            PreviewFailure::from_archive_error(&error),
            PreviewFailure::VolumesUnavailable,
            "{error}"
        );
    }
    // A layout ArcForge recognizes and does not read is unsupported, as
    // an unsupported format is, not an unreadable file.
    for layout in [
        UnsupportedLayout::SplitZip,
        UnsupportedLayout::RarRecoveryVolume,
        UnsupportedLayout::EnclosedRarVolume,
        UnsupportedLayout::ArjVolume,
        UnsupportedLayout::InstallShieldVolume,
    ] {
        assert_eq!(
            PreviewFailure::from_archive_error(&ArchiveError::UnsupportedLayout(layout)),
            PreviewFailure::Unsupported
        );
    }
}
