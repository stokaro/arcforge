//! End-to-end decision tests use the independent raw ZIP fixture builder.

use super::*;
use std::sync::Arc;

#[derive(Default)]
struct Edits {
    removed: BTreeSet<EntryId>,
    renamed: Renames,
    utf8: Utf8Conversions,
}

impl Edits {
    fn borrowed(&self) -> ArchiveEdits<'_> {
        ArchiveEdits {
            removed: &self.removed,
            renamed: &self.renamed,
            utf8: &self.utf8,
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        }
    }
}

fn choice(encoding: FilenameEncoding) -> FilenameChoice {
    FilenameChoice {
        encoding: Some(encoding),
        ..FilenameChoice::default()
    }
}

fn review(
    source: &Arc<ArchiveSnapshot>,
    edits: &Edits,
    scope: &FilenameDecisionScope,
    proposed: FilenameChoice,
) -> FilenameDecisionPreview {
    preview_filename_decision(
        source,
        edits.borrowed(),
        scope,
        proposed,
        &FilenameDecisionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

fn apply(
    source: &Arc<ArchiveSnapshot>,
    edits: &Edits,
    preview: &FilenameDecisionPreview,
) -> Result<Arc<ArchiveSnapshot>, ArchiveError> {
    apply_filename_decision(
        source,
        edits.borrowed(),
        preview,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
}

fn mixed() -> ZipFixture {
    let mut unicode = EntryFixture::stored("group/文.txt".as_bytes(), b"unicode");
    unicode.flags = 1 << 11;
    zip_fixture(
        &[
            EntryFixture::stored(b"group/\xb8.txt", b"cp850"),
            unicode,
            EntryFixture::stored(b"other/\xb8.txt", b"outside"),
        ],
        b"original comment",
    )
}

#[test]
fn group_preview_is_transactional_and_normal_fallback_preserves_declared_unicode() {
    let fixture = mixed();
    let file = TempArchive::new(&fixture.bytes);
    let source = Arc::new(file.open());
    let edits = Edits::default();
    let scope = FilenameDecisionScope::Entries(BTreeSet::from([0, 1]));
    let preview = review(&source, &edits, &scope, choice(FilenameEncoding::Cp850));
    assert_eq!(preview.rows.len(), 2);
    assert_eq!(preview.rows[0].previous_path, "group/╕.txt");
    assert_eq!(preview.rows[0].proposed_path, "group/©.txt");
    assert_eq!(preview.rows[0].state, NameState::Resolved);
    assert_eq!(preview.rows[0].encoding, Some(FilenameEncoding::Cp850));
    assert_eq!(preview.rows[1].previous_path, "group/文.txt");
    assert_eq!(preview.rows[1].proposed_path, "group/文.txt");
    assert_eq!(preview.rows[1].provenance, NameProvenance::DeclaredUtf8);
    assert!(!preview.rows[1].declarations_overridden);
    assert!(preview.can_apply && preview.can_place);
    // A dropped preview is Cancel: the active source and filesystem stay intact.
    assert_eq!(source.policy, FilenamePolicy::default());
    assert_eq!(source.entries[0].name.state, NameState::Provisional);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);

    let accepted = apply(&source, &edits, &preview).unwrap();
    assert_eq!(accepted.id, source.id);
    assert_eq!(accepted.metadata_revision, source.metadata_revision);
    assert_eq!(accepted.entries[2].name.state, NameState::Provisional);
    assert_eq!(
        accepted.policy.entries.keys().copied().collect::<Vec<_>>(),
        [0, 1]
    );
    for (old, new) in source.entries.iter().zip(&accepted.entries) {
        assert_eq!(old.id, new.id);
        assert_eq!(old.raw_name_hex, new.raw_name_hex);
        assert_eq!(old.raw_local_name_hex, new.raw_local_name_hex);
        assert_eq!(old.raw_extra_hex, new.raw_extra_hex);
        assert_eq!(old.raw_comment_hex, new.raw_comment_hex);
    }
    let destination = file.directory.join("selected");
    let report = extract_archive(
        &accepted,
        &ExtractionSelection::Entries(vec![0, 1]),
        &destination,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(fs::read(destination.join("group/©.txt")).unwrap(), b"cp850");
    assert_eq!(
        fs::read(destination.join("group/文.txt")).unwrap(),
        b"unicode"
    );
    assert!(!destination.join("other").exists());
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn explicit_cp437_accepts_the_current_name_without_rewriting_it() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"\x82.txt", b"payload")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let source = Arc::new(file.open());
    let edits = Edits::default();
    let preview = review(
        &source,
        &edits,
        &FilenameDecisionScope::Archive,
        choice(FilenameEncoding::Cp437),
    );
    assert_eq!(preview.rows[0].previous_path, preview.rows[0].proposed_path);
    assert_eq!(preview.rows[0].previous_state, NameState::Provisional);
    assert_eq!(preview.rows[0].state, NameState::Resolved);
    let accepted = apply(&source, &edits, &preview).unwrap();
    assert_eq!(
        accepted.entries[0].name.provenance,
        NameProvenance::UserFallback
    );
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn reset_keeps_staged_names_deletions_and_ids_and_requires_a_new_placement_decision() {
    let fixture = mixed();
    let file = TempArchive::new(&fixture.bytes);
    let source = Arc::new(file.open());
    let mut edits = Edits::default();
    let accepted = apply(
        &source,
        &edits,
        &review(
            &source,
            &edits,
            &FilenameDecisionScope::Archive,
            choice(FilenameEncoding::Cp850),
        ),
    )
    .unwrap();
    edits.renamed.insert(1, Arc::from("group/renamed.txt"));
    edits.removed.insert(2);
    let reset = review(
        &accepted,
        &edits,
        &FilenameDecisionScope::Archive,
        FilenameChoice::default(),
    );
    assert!(reset.can_apply);
    assert!(!reset.can_place);
    assert_eq!(reset.unresolved_entries, [0]);
    assert_eq!(
        reset
            .rows
            .iter()
            .map(|row| row.entry_id)
            .collect::<Vec<_>>(),
        [0, 1]
    );
    assert_eq!(reset.rows[1].proposed_path, "group/renamed.txt");
    assert_eq!(reset.rows[1].provenance, NameProvenance::StagedRename);
    let automatic = apply(&accepted, &edits, &reset).unwrap();
    assert_eq!(automatic.policy, FilenamePolicy::default());
    let projected = project_names(&automatic, edits.borrowed(), &CancellationToken::new()).unwrap();
    assert_eq!(projected.entries[1].name.display, "group/renamed.txt");
    assert_eq!(edits.removed, BTreeSet::from([2]));
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn scoped_automatic_is_independent_of_an_archive_fallback() {
    let fixture = mixed();
    let file = TempArchive::new(&fixture.bytes);
    let source = Arc::new(file.open());
    let edits = Edits::default();
    let accepted = apply(
        &source,
        &edits,
        &review(
            &source,
            &edits,
            &FilenameDecisionScope::Archive,
            choice(FilenameEncoding::Cp850),
        ),
    )
    .unwrap();
    let reset = review(
        &accepted,
        &edits,
        &FilenameDecisionScope::Entries(BTreeSet::from([0])),
        FilenameChoice::default(),
    );
    let reset = apply(&accepted, &edits, &reset).unwrap();
    assert_eq!(reset.entries[0].name.state, NameState::Provisional);
    assert_eq!(
        reset.entries[2].name.encoding,
        Some(FilenameEncoding::Cp850)
    );
    assert_eq!(reset.policy.archive.encoding, Some(FilenameEncoding::Cp850));
}

#[test]
fn preview_rejects_case_normalization_file_and_directory_collisions_including_outside_scope() {
    for names in [
        vec!["A.txt", "a.txt"],
        vec!["café.txt", "cafe\u{301}.txt"],
        vec!["Folder/a.txt", "folder/b.txt"],
        vec!["folder", "folder/file.txt"],
        vec!["folder/", "folder/"],
    ] {
        let entries = names
            .iter()
            .map(|name| {
                let mut entry = EntryFixture::stored(name.as_bytes(), b"");
                entry.flags = 1 << 11;
                entry
            })
            .collect::<Vec<_>>();
        let fixture = zip_fixture(&entries, b"");
        let file = TempArchive::new(&fixture.bytes);
        let source = Arc::new(file.open());
        let edits = Edits::default();
        let preview = review(
            &source,
            &edits,
            &FilenameDecisionScope::Entries(BTreeSet::from([0])),
            choice(FilenameEncoding::Cp850),
        );
        assert!(!preview.can_apply, "{names:?}");
        assert!(!preview.can_place);
        assert!(
            preview
                .collisions
                .iter()
                .any(|collision| collision.entries == [0, 1]),
            "{names:?}"
        );
        assert!(!preview.rows[0].problems.is_empty());
        assert!(apply(&source, &edits, &preview).is_err());
        assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
    }
}

#[test]
fn a_path_that_an_extraction_changes_or_leaves_out_does_not_stop_the_choice() {
    for name in [
        "../escape.txt",
        "/absolute",
        "CON.txt",
        "folder\\file.txt",
        "a//b",
    ] {
        let fixture = zip_fixture(&[EntryFixture::stored(name.as_bytes(), b"payload")], b"");
        let file = TempArchive::new(&fixture.bytes);
        let source = Arc::new(file.open());
        let preview = review(
            &source,
            &Edits::default(),
            &FilenameDecisionScope::Archive,
            choice(FilenameEncoding::Cp850),
        );
        assert!(preview.can_apply && preview.can_place, "{name}");
        assert!(preview.rows[0].problems.is_empty(), "{name}");
        assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    }
}

#[test]
fn invalid_declaration_requires_a_valid_concrete_recovery() {
    let mut entry = EntryFixture::stored(b"\xff.txt", b"payload");
    entry.flags = 1 << 11;
    let file = TempArchive::new(&zip_fixture(&[entry], b"").bytes);
    let source = Arc::new(file.open());
    let edits = Edits::default();
    let normal = review(
        &source,
        &edits,
        &FilenameDecisionScope::Archive,
        choice(FilenameEncoding::Cp850),
    );
    assert!(!normal.can_apply);
    assert_eq!(normal.rows[0].state, NameState::Invalid);
    let recovery = review(
        &source,
        &edits,
        &FilenameDecisionScope::Archive,
        FilenameChoice {
            recovery: true,
            ..choice(FilenameEncoding::Cp850)
        },
    );
    assert!(recovery.can_apply);
    assert!(recovery.rows[0].declarations_overridden);
    assert_eq!(recovery.rows[0].provenance, NameProvenance::Recovery);
    assert_eq!(
        apply(&source, &edits, &recovery).unwrap().entries[0]
            .name
            .state,
        NameState::Resolved
    );
}

#[test]
fn conflicting_header_declarations_require_a_header_qualified_choice() {
    let mut entry = EntryFixture::stored(b"legacy.txt", b"payload");
    entry.extra = unicode_path(&entry.name, "central.txt");
    entry.local_extra = Some(unicode_path(&entry.name, "local.txt"));
    let file = TempArchive::new(&zip_fixture(&[entry], b"").bytes);
    let source = Arc::new(file.open());
    let edits = Edits::default();
    let scope = FilenameDecisionScope::Entries(BTreeSet::from([0]));
    let normal = review(&source, &edits, &scope, choice(FilenameEncoding::Cp850));
    assert_eq!(normal.rows[0].state, NameState::Conflict);
    assert!(!normal.can_apply);
    let selected = review(
        &source,
        &edits,
        &scope,
        FilenameChoice {
            representation: Some(NameCandidateId::LocalUnicode(0)),
            ..FilenameChoice::default()
        },
    );
    assert_eq!(selected.rows[0].proposed_path, "local.txt");
    assert!(selected.rows[0].declarations_overridden);
    assert!(
        selected.rows[0]
            .evidence
            .iter()
            .any(|item| item.display == "central.txt")
    );
    assert_eq!(
        apply(&source, &edits, &selected).unwrap().entries[0]
            .name
            .state,
        NameState::Resolved
    );
}

#[test]
fn apply_rejects_changed_edits_policy_document_or_local_metadata() {
    let fixture = mixed();
    let file = TempArchive::new(&fixture.bytes);
    let source = Arc::new(file.open());
    let mut edits = Edits::default();
    let preview = review(
        &source,
        &edits,
        &FilenameDecisionScope::Archive,
        choice(FilenameEncoding::Cp850),
    );
    edits.removed.insert(1);
    assert_eq!(
        apply(&source, &edits, &preview).unwrap_err(),
        ArchiveError::SourceChanged
    );
    edits.removed.clear();
    edits.renamed.insert(1, Arc::from("other.txt"));
    assert_eq!(
        apply(&source, &edits, &preview).unwrap_err(),
        ArchiveError::SourceChanged
    );
    edits.renamed.clear();
    let other_document = Arc::new(file.open());
    assert_eq!(
        apply(&other_document, &edits, &preview).unwrap_err(),
        ArchiveError::SourceChanged
    );
    let changed_policy = Arc::new(
        reinterpret(
            &source,
            &FilenamePolicy {
                archive: choice(FilenameEncoding::Cp866),
                ..FilenamePolicy::default()
            },
            &CancellationToken::new(),
        )
        .unwrap(),
    );
    assert_eq!(
        apply(&changed_policy, &edits, &preview).unwrap_err(),
        ArchiveError::SourceChanged
    );

    let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    let mut changed = fixture.bytes.clone();
    changed[30] = b'G'; // Local name only; central/footer, length and timestamp unchanged.
    fs::write(&file.path, &changed).unwrap();
    File::options()
        .write(true)
        .open(&file.path)
        .unwrap()
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    assert_eq!(
        apply(&source, &edits, &preview).unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert_eq!(fs::read(&file.path).unwrap(), changed);
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
}

#[test]
fn public_preview_fields_cannot_authorize_or_substitute_a_decision() {
    let file = TempArchive::new(&mixed().bytes);
    let source = Arc::new(file.open());
    let edits = Edits::default();
    let mut valid = review(
        &source,
        &edits,
        &FilenameDecisionScope::Archive,
        choice(FilenameEncoding::Cp850),
    );
    valid.proposed_policy.archive = choice(FilenameEncoding::Cp866);
    valid.rows.clear();
    let applied = apply(&source, &edits, &valid).unwrap();
    assert_eq!(
        applied.policy.archive.encoding,
        Some(FilenameEncoding::Cp850)
    );

    let unsafe_file = TempArchive::new(
        &zip_fixture(
            &[
                EntryFixture::stored(b"same.txt", b"payload"),
                EntryFixture::stored(b"SAME.txt", b"payload"),
            ],
            b"",
        )
        .bytes,
    );
    let unsafe_source = Arc::new(unsafe_file.open());
    let mut invalid = review(
        &unsafe_source,
        &edits,
        &FilenameDecisionScope::Archive,
        choice(FilenameEncoding::Cp850),
    );
    invalid.can_apply = true;
    invalid.can_place = true;
    invalid.rows.clear();
    assert!(apply(&unsafe_source, &edits, &invalid).is_err());
}

#[test]
fn preview_rejects_empty_removed_unknown_and_out_of_scope_selections() {
    let file = TempArchive::new(&mixed().bytes);
    let source = Arc::new(file.open());
    let mut edits = Edits::default();
    edits.removed.insert(1);
    for ids in [BTreeSet::new(), BTreeSet::from([1]), BTreeSet::from([99])] {
        assert!(
            preview_filename_decision(
                &source,
                edits.borrowed(),
                &FilenameDecisionScope::Entries(ids),
                choice(FilenameEncoding::Cp850),
                &FilenameDecisionLimits::default(),
                &CancellationToken::new(),
            )
            .is_err()
        );
    }
    let policy = FilenamePolicy {
        archive: choice(FilenameEncoding::Cp850),
        ..FilenamePolicy::default()
    };
    assert!(
        preview_filename_policy(
            &source,
            edits.borrowed(),
            &FilenameDecisionScope::Entries(BTreeSet::from([0])),
            &policy,
            &FilenameDecisionLimits::default(),
            &CancellationToken::new(),
        )
        .is_err()
    );
    assert!(
        preview_filename_decision(
            &source,
            Edits::default().borrowed(),
            &FilenameDecisionScope::Entries(BTreeSet::from([0, 1])),
            FilenameChoice {
                representation: Some(NameCandidateId::CentralRaw(FilenameEncoding::Cp850)),
                ..FilenameChoice::default()
            },
            &FilenameDecisionLimits::default(),
            &CancellationToken::new(),
        )
        .is_err()
    );
}

#[test]
fn heterogeneous_policy_preview_uses_one_scope_and_preserves_original_policy() {
    let file = TempArchive::new(&mixed().bytes);
    let source = Arc::new(file.open());
    let edits = Edits::default();
    let mut proposed = FilenamePolicy::default();
    proposed.entries.insert(0, choice(FilenameEncoding::Cp850));
    proposed.entries.insert(2, choice(FilenameEncoding::Cp866));
    let preview = preview_filename_policy(
        &source,
        edits.borrowed(),
        &FilenameDecisionScope::Entries(BTreeSet::from([0, 2])),
        &proposed,
        &FilenameDecisionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(preview.rows[0].encoding, Some(FilenameEncoding::Cp850));
    assert_eq!(preview.rows[1].encoding, Some(FilenameEncoding::Cp866));
    assert_eq!(source.policy, FilenamePolicy::default());
    assert_eq!(apply(&source, &edits, &preview).unwrap().policy, proposed);
}

#[test]
fn preview_bounds_entries_text_path_index_reads_time_and_cancellation() {
    let file = TempArchive::new(&mixed().bytes);
    let source = Arc::new(file.open());
    let edits = Edits::default();
    let limits = [
        FilenameDecisionLimits {
            max_entries: 1,
            ..FilenameDecisionLimits::default()
        },
        FilenameDecisionLimits {
            max_preview_bytes: 1,
            ..FilenameDecisionLimits::default()
        },
        FilenameDecisionLimits {
            max_path_nodes: 1,
            ..FilenameDecisionLimits::default()
        },
        FilenameDecisionLimits {
            max_read_bytes: 1,
            ..FilenameDecisionLimits::default()
        },
        FilenameDecisionLimits {
            operation_timeout: Duration::ZERO,
            ..FilenameDecisionLimits::default()
        },
    ];
    for limits in limits {
        let result = preview_filename_decision(
            &source,
            edits.borrowed(),
            &FilenameDecisionScope::Archive,
            choice(FilenameEncoding::Cp850),
            &limits,
            &CancellationToken::new(),
        );
        assert!(
            matches!(result, Err(ArchiveError::LimitExceeded(_))),
            "{result:?}"
        );
    }
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        preview_filename_decision(
            &source,
            edits.borrowed(),
            &FilenameDecisionScope::Archive,
            choice(FilenameEncoding::Cp850),
            &FilenameDecisionLimits::default(),
            &cancel,
        )
        .unwrap_err(),
        ArchiveError::Cancelled
    );
    assert_eq!(source.policy, FilenamePolicy::default());
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
}

#[test]
fn apply_cannot_substitute_an_identical_conversion_from_a_different_ordinal() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"same.txt", b"first"),
            EntryFixture::stored(b"same.txt", b"second"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let source = Arc::new(file.open());
    let mut first = Edits::default();
    first.removed.insert(1);
    let first_plan = plan_utf8_conversion(
        &source,
        first.borrowed(),
        &BTreeSet::from([0]),
        CommentChoice::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    first.utf8 = first_plan.conversions;
    let preview = review(
        &source,
        &first,
        &FilenameDecisionScope::Archive,
        choice(FilenameEncoding::Cp850),
    );
    let mut second = Edits::default();
    second.removed.insert(0);
    let mut second_plan = plan_utf8_conversion(
        &source,
        second.borrowed(),
        &BTreeSet::from([1]),
        CommentChoice::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let substituted = second_plan.conversions.remove(&1).unwrap();
    assert_eq!(first.utf8[&0].name(), substituted.name());
    assert_eq!(first.utf8[&0].comment(), substituted.comment());
    first.utf8.insert(0, substituted);
    assert_eq!(
        apply(&source, &first, &preview).unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}
