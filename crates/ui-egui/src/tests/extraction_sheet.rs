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
        TopLevel::One("Project".into())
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
        TopLevel::One("b.txt".into())
    );
    assert_eq!(workspace.extraction.placement, Placement::ExistingDirectory);
    assert_eq!(
        workspace.extraction_top_level(ExtractionScope::All),
        TopLevel::Several
    );

    // Choosing another folder keeps a placement the user changed.
    workspace.extraction.placement = Placement::NewDirectory;
    workspace.review_extraction_parent(ExtractionScope::Selected, several.directory.clone(), true);
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);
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
    // Even Replace leaves a folder alone.
    workspace.extraction_defaults.files = ConflictChoice::Replace;
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    extract(&mut workspace, &context);

    let list = conflicts(&mut workspace);
    let item = list.item(0).clone();
    assert_eq!(
        item.action,
        OutputAction::Blocked {
            reason: BlockReason::FolderInTheWay
        }
    );
    assert_eq!(
        allowed(&item),
        [ConflictChoice::KeepBoth, ConflictChoice::Skip]
    );
    assert!(!list.any_allows(ConflictChoice::Replace));
    list.apply_to_all(ConflictChoice::Replace);
    assert!(!list.complete());
    // A choice that does not fit the row is ignored.
    list.choices
        .insert(item.path.clone(), ConflictChoice::Replace);
    assert!(!list.complete());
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

    workspace.review_extraction_parent(ExtractionScope::Selected, out.clone(), false);
    assert_eq!(workspace.extraction_defaults.files, ConflictChoice::Replace);
    let text = frame(&mut workspace);
    assert!(text.contains("Replace"), "{text}");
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
