//! The extraction sheet: proposed placement, conflict choices, the list of
//! items that need a choice, and the report for an existing folder.

use arcforge_core::archive::{BlockReason, ConflictChoice, ExistingKind, OutputAction};

use super::super::extract_into::{ConflictStep, Conflicts, TopLevel, allowed};
use super::*;

fn archive(entries: &[(&[u8], &[u8])]) -> Fixture {
    let fixture = Fixture::new(b"placeholder.txt");
    fs::write(&fixture.path, stored_zip_entries(entries)).unwrap();
    fixture
}

fn open(fixture: &Fixture) -> ArchiveWorkspace {
    ArchiveWorkspace {
        document: Some(fixture.document()),
        ..Default::default()
    }
}

/// An existing folder next to the archive.
fn folder(fixture: &Fixture) -> PathBuf {
    let folder = fixture.directory.join("out");
    fs::create_dir(&folder).unwrap();
    folder
}

fn keep_both_name(stem: &str, extension: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("{stem} 2{extension}")
    } else {
        format!("{stem} (2){extension}")
    }
}

fn report(workspace: &ArchiveWorkspace) -> &ExtractionReport {
    match &workspace.extraction.state {
        ExtractionState::Finished(Ok(report)) => report,
        _ => panic!(
            "extraction did not finish with a report: status {:?}, error {:?}",
            workspace.status, workspace.error
        ),
    }
}

fn conflicts(workspace: &mut ArchiveWorkspace) -> &mut Conflicts {
    match &mut workspace.extraction.state {
        ExtractionState::Conflicts(conflicts) => conflicts,
        _ => panic!(
            "no conflict list: status {:?}, error {:?}",
            workspace.status, workspace.error
        ),
    }
}

/// Start the sheet's extraction and run it, including the check that lists
/// the items in the way, which the sheet submits on the next frame.
fn extract(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    workspace.start_extraction(context);
    finish_job(workspace);
    if workspace.extraction.recheck {
        frame(workspace);
        finish_job(workspace);
    }
}

#[test]
fn the_sheet_proposes_a_new_folder_only_for_several_top_level_items() {
    let single = archive(&[(b"Project/a.txt", b"a"), (b"Project/b.txt", b"b")]);
    let mut workspace = open(&single);
    workspace.review_extraction_parent(ExtractionScope::All, single.directory.clone(), false);
    assert_eq!(
        workspace.extraction.top_level,
        TopLevel::One {
            name: "Project".into(),
            folder: true
        }
    );
    assert_eq!(workspace.extraction.placement, Placement::ExistingDirectory);
    let text = frame(&mut workspace);
    assert!(text.contains("Everything is inside “Project”"), "{text}");
    assert!(text.contains("Directly in “"), "{text}");

    let several = archive(&[(b"a.txt", b"a"), (b"b.txt", b"b")]);
    let mut workspace = open(&several);
    workspace.review_extraction_parent(ExtractionScope::All, several.directory.clone(), false);
    assert_eq!(workspace.extraction.top_level, TopLevel::Several);
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);

    // One selected file goes directly into the folder; the whole archive
    // gets a new folder.
    workspace.selected_entries = BTreeSet::from([1]);
    workspace.review_extraction_parent(ExtractionScope::Selected, several.directory.clone(), false);
    assert_eq!(
        workspace.extraction.top_level,
        TopLevel::One {
            name: "b.txt".into(),
            folder: false
        }
    );
    assert_eq!(workspace.extraction.placement, Placement::ExistingDirectory);
    let text = frame(&mut workspace);
    assert!(text.contains("One file, so no extra folder"), "{text}");
    assert_eq!(
        workspace.extraction_top_level(ExtractionScope::All),
        TopLevel::Several
    );

    // Choosing another folder keeps a placement the user changed.
    workspace.extraction.placement = Placement::NewDirectory;
    workspace.extraction.placement_chosen = true;
    workspace.review_extraction_parent(ExtractionScope::Selected, several.directory.clone(), true);
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);
    assert!(workspace.extraction.placement_chosen);
}

#[test]
fn the_placement_follows_the_selection_and_layout_until_it_is_picked() {
    let fixture = archive(&[
        (b"docs/a.txt", b"a"),
        (b"docs/b.txt", b"b"),
        (b"img/c.png", b"c"),
        (b"readme.txt", b"r"),
    ]);
    let mut workspace = open(&fixture);
    workspace.selected_entries = BTreeSet::from([0]);
    workspace.review_extraction_parent(ExtractionScope::Selected, fixture.directory.clone(), false);
    assert_eq!(workspace.extraction.placement, Placement::ExistingDirectory);

    // Selecting another top-level item while the sheet is open proposes a
    // new folder, and the hint follows.
    workspace.selected_entries.insert(2);
    let text = frame(&mut workspace);
    assert_eq!(workspace.extraction.top_level, TopLevel::Several);
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);
    assert!(text.contains("Extract 2 selected items"), "{text}");
    assert!(text.contains("several top-level items"), "{text}");
    workspace.selected_entries.remove(&2);
    frame(&mut workspace);
    assert_eq!(workspace.extraction.placement, Placement::ExistingDirectory);

    // Without the archive's folders, one folder's files would land loose.
    workspace.extraction_defaults.flatten = true;
    let text = frame(&mut workspace);
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);
    assert!(text.contains("spreads the files out"), "{text}");
    // A single file still goes directly in.
    workspace.selected_entries = BTreeSet::from([3]);
    frame(&mut workspace);
    assert_eq!(workspace.extraction.placement, Placement::ExistingDirectory);
    workspace.extraction_defaults.flatten = false;

    // A placement the user picked stays.
    workspace.extraction.placement = Placement::NewDirectory;
    workspace.extraction.placement_chosen = true;
    workspace.selected_entries = BTreeSet::from([0]);
    let text = frame(&mut workspace);
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);
    assert!(text.contains("Everything is inside “docs”"), "{text}");
}

#[test]
fn extracting_directly_into_a_folder_keeps_what_is_already_there() {
    let fixture = archive(&[(b"Project/a.txt", b"new")]);
    let out = folder(&fixture);
    fs::write(out.join("other.txt"), b"other").unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    extract(&mut workspace, &context);
    let report = report(&workspace);
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert!(!report.destination_created);
    assert_eq!(fs::read(out.join("Project/a.txt")).unwrap(), b"new");
    assert_eq!(fs::read(out.join("other.txt")).unwrap(), b"other");
    assert!(!fixture.directory.join("fixture-extracted").exists());
}

#[test]
fn existing_items_are_listed_and_nothing_is_written_until_each_has_a_choice() {
    let fixture = archive(&[(b"Project/a.txt", b"new"), (b"Project/b.txt", b"b")]);
    let out = folder(&fixture);
    fs::create_dir(out.join("Project")).unwrap();
    fs::write(out.join("Project/a.txt"), b"old").unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    extract(&mut workspace, &context);

    let list = conflicts(&mut workspace);
    assert_eq!(list.rows.len(), 1);
    let item = list.item(0).clone();
    assert_eq!(item.path, "Project/a.txt");
    assert_eq!(item.existing, Some(ExistingKind::File));
    assert_eq!(
        allowed(&item),
        [
            ConflictChoice::Replace,
            ConflictChoice::KeepNewer,
            ConflictChoice::KeepBoth,
            ConflictChoice::Skip
        ]
    );
    assert!(!list.complete());
    assert!(list.summary().contains("1 new item"), "{}", list.summary());
    assert!(
        list.summary().contains("1 folder merged"),
        "{}",
        list.summary()
    );
    assert!(
        !out.join("Project/b.txt").exists(),
        "nothing is written yet"
    );
    let text = frame(&mut workspace);
    assert!(text.contains("1 item already exists in “out”"), "{text}");
    assert!(text.contains("Nothing has been written yet"), "{text}");
    assert!(text.contains("0 of 1 items have a choice"), "{text}");

    // Extract does nothing while a row has no choice.
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Conflicts(_)
    ));
    conflicts(&mut workspace).apply_to_all(ConflictChoice::KeepBoth);
    assert!(conflicts(&mut workspace).complete());
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    finish_job(&mut workspace);

    let report = report(&workspace);
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.kept_both.len(), 1);
    assert_eq!(report.directories_merged, 1);
    let kept = keep_both_name("a", ".txt");
    assert_eq!(fs::read(out.join("Project/a.txt")).unwrap(), b"old");
    assert_eq!(fs::read(out.join("Project").join(&kept)).unwrap(), b"new");
    assert_eq!(fs::read(out.join("Project/b.txt")).unwrap(), b"b");
    let text = frame(&mut workspace);
    assert!(text.contains("1 kept with a new name"), "{text}");
    assert!(text.contains("1 folder merged"), "{text}");
}

#[test]
fn a_choice_made_before_a_new_conflict_appears_is_kept() {
    let fixture = archive(&[(b"Project/a.txt", b"new"), (b"Project/b.txt", b"b")]);
    let out = folder(&fixture);
    fs::create_dir(out.join("Project")).unwrap();
    fs::write(out.join("Project/a.txt"), b"old").unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    extract(&mut workspace, &context);
    conflicts(&mut workspace).apply_to_all(ConflictChoice::Replace);

    // Another program creates b.txt while the list is open.
    fs::write(out.join("Project/b.txt"), b"theirs").unwrap();
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    finish_job(&mut workspace);
    assert!(workspace.extraction.recheck);
    frame(&mut workspace);
    finish_job(&mut workspace);
    let list = conflicts(&mut workspace);
    assert_eq!(list.rows.len(), 1);
    assert_eq!(list.item(0).path, "Project/b.txt");
    assert_eq!(fs::read(out.join("Project/a.txt")).unwrap(), b"old");
    list.apply_to_all(ConflictChoice::Skip);
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    finish_job(&mut workspace);

    let report = report(&workspace);
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.replaced.len(), 1);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(fs::read(out.join("Project/a.txt")).unwrap(), b"new");
    assert_eq!(fs::read(out.join("Project/b.txt")).unwrap(), b"theirs");
}

#[test]
fn a_folder_in_the_way_can_only_be_skipped_or_kept_beside() {
    let fixture = archive(&[(b"report.txt", b"new")]);
    let out = folder(&fixture);
    fs::create_dir(out.join("report.txt")).unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    // Ask lists the folder as what it is, and even Replace leaves it alone.
    for files in [ConflictChoice::Replace, ConflictChoice::Stop] {
        workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
        workspace.extraction_defaults.files = files;
        extract(&mut workspace, &context);
        let list = conflicts(&mut workspace);
        let item = list.item(0).clone();
        assert_eq!(
            item.action,
            OutputAction::Blocked {
                reason: BlockReason::FolderInTheWay
            },
            "{files:?}"
        );
        assert_eq!(
            allowed(&item),
            [ConflictChoice::KeepBoth, ConflictChoice::Skip]
        );
    }
    let list = conflicts(&mut workspace);
    assert!(!list.any_allows(ConflictChoice::Replace));
    list.apply_to_all(ConflictChoice::Replace);
    assert!(!list.complete());
    // A choice that does not fit the row is ignored.
    list.set(0, ConflictChoice::Replace);
    assert!(!list.complete());
    assert_eq!(list.chosen(), 0);
    let text = frame(&mut workspace);
    assert!(text.contains("Folder"), "{text}");
    assert!(!text.contains("Apply to all:\nReplace"), "{text}");

    conflicts(&mut workspace).apply_to_all(ConflictChoice::Skip);
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    finish_job(&mut workspace);
    let report = report(&workspace);
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.skipped.len(), 1);
    assert!(out.join("report.txt").is_dir());
}

#[test]
fn back_and_cancel_leave_the_folder_untouched() {
    let fixture = archive(&[(b"a.txt", b"new")]);
    let out = folder(&fixture);
    fs::write(out.join("a.txt"), b"old").unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    extract(&mut workspace, &context);
    conflicts(&mut workspace).apply_to_all(ConflictChoice::Replace);

    workspace.apply_conflict_step(ConflictStep::Back, &context);
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Editing
    ));
    assert!(workspace.extraction.open);
    assert!(
        workspace.extraction.request.is_none(),
        "choices are dropped"
    );

    extract(&mut workspace, &context);
    workspace.apply_conflict_step(ConflictStep::Dismiss, &context);
    assert!(!workspace.extraction.open);
    assert!(workspace.current.is_none());
    assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"old");
    assert_eq!(names(&out), ["a.txt"]);
}

#[test]
fn chosen_actions_apply_without_a_list_and_are_remembered() {
    let fixture = archive(&[(b"a.txt", b"new"), (b"b.txt", b"b")]);
    let out = folder(&fixture);
    fs::write(out.join("a.txt"), b"old").unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.selected_entries = BTreeSet::from([0]);
    workspace.review_extraction_parent(ExtractionScope::Selected, out.clone(), false);
    workspace.extraction_defaults.files = ConflictChoice::Replace;
    extract(&mut workspace, &context);
    let report = report(&workspace);
    assert_eq!(report.replaced.len(), 1);
    assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"new");
    assert!(!out.join("b.txt").exists());

    // Replace was for that extraction; the next one asks again.
    workspace.review_extraction_parent(ExtractionScope::Selected, out.clone(), false);
    assert_eq!(workspace.extraction_defaults.files, ConflictChoice::Stop);
    // Other choices are remembered.
    workspace.extraction_defaults.files = ConflictChoice::KeepBoth;
    workspace.extraction_defaults.folders = ConflictChoice::Skip;
    workspace.review_extraction_parent(ExtractionScope::Selected, out.clone(), false);
    assert_eq!(
        workspace.extraction_defaults.files,
        ConflictChoice::KeepBoth
    );
    assert_eq!(workspace.extraction_defaults.folders, ConflictChoice::Skip);
    let text = frame(&mut workspace);
    assert!(text.contains("Keep both"), "{text}");
}

#[test]
fn a_file_in_the_way_of_a_folder_and_the_archive_itself_are_never_offered_replace() {
    // The archive contains an entry with its own file name.
    let fixture = Fixture::new(b"placeholder.txt");
    let own = fixture
        .path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(own.as_bytes(), b"inner"), (b"docs/a.txt", b"a")]),
    )
    .unwrap();
    let source = fs::read(&fixture.path).unwrap();
    fs::write(fixture.directory.join("docs"), b"a file").unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction_defaults.folders = ConflictChoice::Stop;
    extract(&mut workspace, &context);
    let list = conflicts(&mut workspace);
    let mut reasons: Vec<_> = (0..list.rows.len())
        .map(|row| {
            let item = list.item(row);
            assert_eq!(
                allowed(item),
                [ConflictChoice::KeepBoth, ConflictChoice::Skip],
                "{}",
                item.path
            );
            (item.path.clone(), item.action.clone())
        })
        .collect();
    reasons.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        reasons,
        [
            (
                "docs".to_owned(),
                OutputAction::Blocked {
                    reason: BlockReason::NotAFolder
                }
            ),
            (
                own.clone(),
                OutputAction::Blocked {
                    reason: BlockReason::SourceArchive
                }
            ),
        ]
    );
    let text = frame(&mut workspace);
    assert!(text.contains("This archive"), "{text}");
    conflicts(&mut workspace).apply_to_all(ConflictChoice::Skip);
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    finish_job(&mut workspace);
    assert_eq!(
        report(&workspace).skipped.len(),
        3,
        "docs, its file and the archive"
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
}

#[test]
fn extract_in_the_list_waits_for_another_task_and_never_cancels_it() {
    let fixture = archive(&[(b"a.txt", b"new"), (b"b.txt", b"b")]);
    let out = folder(&fixture);
    fs::write(out.join("a.txt"), b"old").unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    extract(&mut workspace, &context);
    conflicts(&mut workspace).apply_to_all(ConflictChoice::KeepBoth);

    // The sheet is not modal: an edit and Save As can start meanwhile.
    workspace.edit(
        EditAction::Delete {
            ids: BTreeSet::from([1]),
            folders: BTreeSet::new(),
            staged: BTreeSet::new(),
        },
        &context,
    );
    finish_job(&mut workspace);
    let saved = fixture.directory.join("saved.zip");
    workspace.start_save_as(saved.clone(), &context);
    assert!(workspace.file_job_active(), "{:?}", workspace.error);
    let ticket = workspace.current;
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    assert_eq!(workspace.current, ticket, "the save was not replaced");
    assert!(workspace.file_job_active());
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Conflicts(_)
    ));
    // While it runs, the list says why Extract is unavailable.
    let text = frame(&mut workspace);
    if workspace.file_job_active() {
        assert!(
            text.contains("available when the current task finishes"),
            "{text}"
        );
    }
    finish_job(&mut workspace);
    assert!(saved.exists(), "the save finished: {:?}", workspace.error);
    assert!(!workspace.hold_window_close());
    assert_eq!(names(&out), ["a.txt"]);
    // The edit changed the document, so Extract now returns to the options.
    workspace.error = None;
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Editing
    ));
    assert_eq!(names(&out), ["a.txt"]);
}

#[test]
fn the_list_goes_back_to_the_options_when_the_archive_changes() {
    let fixture = archive(&[(b"a.txt", b"new"), (b"b.txt", b"b")]);
    let out = folder(&fixture);
    fs::write(out.join("a.txt"), b"old").unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    extract(&mut workspace, &context);
    conflicts(&mut workspace).apply_to_all(ConflictChoice::Replace);
    // An edit, Undo or another interpretation gives a new document.
    workspace.document = Some(fixture.document());
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Editing
    ));
    assert!(workspace.extraction.request.is_none());
    assert!(
        workspace.status.contains("The archive changed"),
        "{}",
        workspace.status
    );
    assert!(workspace.current.is_none());
    assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"old");
    assert_eq!(names(&out), ["a.txt"]);
}

#[test]
fn escape_closes_the_list_as_cancel() {
    let fixture = archive(&[(b"a.txt", b"new")]);
    let out = folder(&fixture);
    fs::write(out.join("a.txt"), b"old").unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    extract(&mut workspace, &context);
    let size = egui::vec2(1100.0, 680.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let escape = |pressed| egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        1,
        vec![escape(true), escape(false)],
    );
    assert!(!workspace.extraction.open);
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Editing
    ));
    assert!(workspace.extraction.request.is_none());
    assert!(
        workspace.status.contains("Extraction cancelled"),
        "{}",
        workspace.status
    );
    assert_eq!(names(&out), ["a.txt"]);
}

#[test]
fn a_flat_extraction_into_a_new_folder_offers_a_choice_for_repeated_names() {
    let fixture = archive(&[(b"x/a.txt", b"x"), (b"y/a.txt", b"y")]);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);
    workspace.extraction_defaults.flatten = true;
    let destination = workspace.extraction.destination.clone();
    let text = frame(&mut workspace);
    assert!(text.contains("If names repeat"), "{text}");
    extract(&mut workspace, &context);
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Finished(Err(ArchiveError::PathCollision { .. }))
    ));
    let text = frame(&mut workspace);
    assert!(text.contains("under “If names repeat”"), "{text}");
    assert!(!destination.exists());

    workspace.extraction.state = ExtractionState::Editing;
    workspace.extraction_defaults.files = ConflictChoice::KeepBoth;
    extract(&mut workspace, &context);
    assert_eq!(report(&workspace).status, ExtractionStatus::Completed);
    let mut expected = vec!["a.txt".to_owned(), keep_both_name("a", ".txt")];
    expected.sort();
    assert_eq!(names(&destination), expected);
}

#[test]
fn a_flat_extraction_into_a_new_folder_leaves_out_the_archive_folders() {
    let fixture = archive(&[(b"docs/a.txt", b"a"), (b"img/b.png", b"b")]);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);
    workspace.extraction_defaults.flatten = true;
    let destination = workspace.extraction.destination.clone();
    extract(&mut workspace, &context);
    assert_eq!(report(&workspace).status, ExtractionStatus::Completed);
    assert_eq!(names(&destination), ["a.txt", "b.png"]);
}

fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}
