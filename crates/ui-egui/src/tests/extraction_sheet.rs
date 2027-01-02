//! The extraction sheet: proposed placement, conflict choices, the list of
//! items that need a choice, and the report for an existing folder.

use arcforge_core::archive::{
    BlockReason, ConflictChoice, ExistingKind, ExtractionLimits, OutputAction, local_zone,
};

use super::super::extract_into::{ConflictStep, Conflicts, TopLevel, allowed};
use super::*;

pub(super) mod mac_metadata;
#[cfg(target_os = "macos")]
mod macos_passwords;
#[cfg(target_os = "macos")]
mod macos_workspace;
mod memory;
mod stale_passwords;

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

// Password retries use this helper too. Report the stage without logging
// the workspace's free-form status or error text.
#[track_caller]
fn report(workspace: &ArchiveWorkspace) -> &ExtractionReport {
    match &workspace.extraction.state {
        ExtractionState::Finished(Ok(report)) => report,
        ExtractionState::Finished(Err(_)) => panic!("extraction finished with an error"),
        ExtractionState::Editing => panic!("extraction is still in the editor"),
        ExtractionState::Running { .. } => panic!("extraction is still running"),
        ExtractionState::Conflicts(_) => panic!("extraction needs conflict decisions"),
        ExtractionState::Interrupted(_) => panic!("extraction was interrupted"),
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
    start_default_extraction(workspace, context);
    finish_job(workspace);
    if workspace.extraction.recheck {
        frame(workspace);
        finish_job(workspace);
    }
}

#[test]
fn extraction_form_and_start_agree_when_the_folder_or_selection_is_invalid() {
    let fixture = archive(&[(b"one.txt", b"one"), (b"two.txt", b"two")]);
    let parent = folder(&fixture);
    let source = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);
    assert_eq!(workspace.extraction.input_error(0), None);

    workspace.extraction.name_input = "nested/output".into();
    let name_error = workspace.extraction.input_error(0).expect("invalid folder");
    workspace.start_extraction(&context);
    assert_eq!(workspace.error.as_deref(), Some(name_error));
    assert!(workspace.extraction.request.is_none());

    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction.scope = ExtractionScope::Selected;
    let selection_error = workspace
        .extraction
        .input_error(0)
        .expect("empty selection");
    assert_ne!(name_error, selection_error);
    workspace.start_extraction(&context);
    assert_eq!(workspace.error.as_deref(), Some(selection_error));
    assert!(workspace.extraction.request.is_none());
    assert!(fs::read_dir(parent).unwrap().next().is_none());
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
}

#[test]
fn native_destination_form_preserves_changes_and_ignores_a_stale_sheet_reply() {
    use ExtractionFormAction as Action;

    let fixture = archive(&[(b"one.txt", b"one"), (b"two.txt", b"two")]);
    let source = fs::read(&fixture.path).unwrap();
    let first = folder(&fixture);
    let second = fixture.directory.join("second destination");
    fs::create_dir(&second).unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.set_native_extraction_form_attached(true);
    workspace.review_extraction_parent(ExtractionScope::All, first.clone(), false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    workspace.answer_native_extraction_form(serial, Action::Options(true), &context);
    assert_eq!(
        workspace.native_extraction_form().unwrap().action,
        "Continue…"
    );
    assert!(!frame(&mut workspace).contains("Leave out empty folders"));

    workspace.answer_native_extraction_form(
        serial,
        Action::FolderName("../invalid".into()),
        &context,
    );
    assert!(!workspace.native_extraction_form().unwrap().can_continue);
    workspace.answer_native_extraction_form(serial, Action::Continue, &context);
    assert!(workspace.extraction.request.is_none());

    workspace.answer_native_extraction_form(serial, Action::NewFolder(false), &context);
    let replace = ExtractionPolicy::ExistingFile
        .choices()
        .iter()
        .position(|choice| *choice == ConflictChoice::Replace)
        .unwrap();
    workspace.answer_native_extraction_form(
        serial,
        Action::ConflictChoice {
            policy: ExtractionPolicy::ExistingFile,
            choice: replace,
        },
        &context,
    );
    workspace.answer_native_extraction_form(serial, Action::NewFolder(true), &context);
    let name = "Reviewed folder";
    workspace.answer_native_extraction_form(serial, Action::FolderName(name.into()), &context);
    workspace.answer_native_extraction_form(serial, Action::Flatten(true), &context);
    let shown_choice = workspace.native_extraction_form().unwrap().policies[0].selected;
    workspace.answer_native_extraction_form(
        serial,
        Action::ConflictChoice {
            policy: ExtractionPolicy::DuplicateName,
            choice: shown_choice,
        },
        &context,
    );
    assert_eq!(workspace.extraction_defaults.files, ConflictChoice::Replace);
    let view = workspace.native_extraction_form().unwrap();
    assert_eq!(view.policies.len(), 1);
    assert_eq!(view.policies[0].policy, ExtractionPolicy::DuplicateName);
    let keep_both = ExtractionPolicy::DuplicateName
        .choices()
        .iter()
        .position(|choice| *choice == ConflictChoice::KeepBoth)
        .unwrap();
    workspace.answer_native_extraction_form(
        serial,
        Action::ConflictChoice {
            policy: ExtractionPolicy::DuplicateName,
            choice: keep_both,
        },
        &context,
    );
    workspace.answer_native_extraction_form(serial, Action::ChooseParent, &context);
    assert!(workspace.native_extraction_form().is_none());
    workspace.answer_native_extraction_form(serial, Action::Cancel, &context);
    assert!(workspace.extraction.open);
    assert!(matches!(
        workspace.native_picker_request.take(),
        Some(NativePickerPurpose::ExtractionParent {
            scope: ExtractionScope::All,
            keep_name: true
        })
    ));
    workspace.review_extraction_parent(ExtractionScope::All, second.clone(), true);

    let view = workspace.native_extraction_form().unwrap();
    assert_ne!(view.serial, serial);
    assert!(view.expanded);
    assert_eq!(view.folder_name, name);
    assert_eq!(view.policies[0].selected, keep_both);
    workspace.answer_native_extraction_form(serial, Action::Continue, &context);
    assert!(workspace.extraction.request.is_none());
    workspace.answer_native_extraction_form(view.serial, Action::Continue, &context);
    assert!(workspace.native_extraction_form().is_none());
    assert!(!second.join(name).exists());
    assert!(fs::read_dir(first).unwrap().next().is_none());
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert_eq!(fs::read(second.join(name).join("one.txt")).unwrap(), b"one");
    assert_eq!(fs::read(second.join(name).join("two.txt")).unwrap(), b"two");
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
}

#[test]
fn native_metadata_review_can_cancel_then_restore_the_previewed_time() {
    let fixture = Fixture::new(b"script.sh");
    let utc_seconds = 1_600_000_000;
    fs::write(
        &fixture.path,
        stored_zip_records(
            &[(b"script.sh", b"payload", 0)],
            Some((utc_seconds, 0o100777)),
        ),
    )
    .unwrap();
    let parent = folder(&fixture);
    let source = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    let alerts = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = alerts.clone();
    let mut answers = [
        NativeAlertAnswer::Action(1),
        NativeAlertAnswer::Cancel,
        NativeAlertAnswer::Action(1),
        NativeAlertAnswer::Action(0),
    ]
    .into_iter();
    workspace.set_native_input_review(Box::new(move |alert, _| {
        recorded.borrow_mut().push(alert);
        Box::pin(std::future::ready(answers.next().expect("native choice")))
    }));
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    workspace.extraction.placement = Placement::NewDirectory;
    let target = workspace.extraction.target();
    for pass in 0..2 {
        workspace.start_extraction(&context);
        let text = frame(&mut workspace);
        assert!(!text.contains("Leave out empty folders"), "{text}");
        assert!(!target.exists());
        workspace.service_native_picker(&NoNativeParent, &context);
        assert_eq!(
            alerts.borrow()[pass * 2].actions[1].label,
            "Review Metadata…"
        );
        finish_job(&mut workspace);
        assert!(workspace.extraction.metadata_review.is_some());
        assert!(!target.exists());
        workspace.service_native_picker(&NoNativeParent, &context);
        let recorded = alerts.borrow();
        let preview = &recorded[pass * 2 + 1];
        let rows = preview.details.as_deref().expect("scrollable metadata");
        assert!(rows.contains("script.sh"), "{rows}");
        let time = arcforge_core::archive::ModifiedTime {
            utc_seconds: Some(1_600_000_000),
            dos_seconds: None,
        };
        let shown = time.in_zone(&local_zone()).unwrap();
        assert!(rows.contains(&format!("to {shown}")), "{rows}");
        if cfg!(unix) {
            assert!(rows.contains("Set permissions to 0777"), "{rows}");
        }
        assert_eq!(preview.actions[0].label, "Extract with Metadata");
        if pass == 0 {
            assert!(workspace.extraction.request.is_none());
            assert!(!target.exists());
        }
    }
    finish_job(&mut workspace);
    let path = target.join("script.sh");
    assert_eq!(fs::read(&path).unwrap(), b"payload");
    assert_eq!(
        fs::metadata(path).unwrap().modified().unwrap(),
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(u64::from(utc_seconds))
    );
    assert_eq!(
        report(&workspace)
            .metadata
            .as_ref()
            .unwrap()
            .modification_times_restored,
        1
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
}

/// Extract without a review gives a file what `tar` and `unzip` give it: the
/// time of the archive, and its mode without what the umask takes away (#1159).
#[cfg(unix)]
#[test]
fn an_extraction_of_the_window_gives_the_usual_permissions_and_times() {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let fixture = Fixture::new(b"script.sh");
    let utc_seconds = 1_600_000_000;
    let record = [(&b"script.sh"[..], &b"payload"[..], 0)];
    let modes = Some((utc_seconds, 0o100777));
    fs::write(&fixture.path, stored_zip_records(&record, modes)).unwrap();
    let parent = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    workspace.extraction.placement = Placement::NewDirectory;
    let target = workspace.extraction.target();
    start_default_extraction(&mut workspace, &context);
    finish_job(&mut workspace);

    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    let probe = parent.join("probe");
    (fs::OpenOptions::new().write(true).create_new(true))
        .mode(0o777)
        .open(&probe)
        .unwrap();
    let written = target.join("script.sh");
    assert_eq!(mode(&written), mode(&probe));
    assert_eq!(
        fs::metadata(&written).unwrap().modified().unwrap(),
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(u64::from(utc_seconds))
    );
    fs::create_dir(parent.join("folder")).unwrap();
    assert_eq!(mode(&target), mode(&parent.join("folder")));
}

#[test]
fn metadata_review_after_keep_both_names_the_copy_and_waits_for_confirmation() {
    let fixture = Fixture::new(b"guide.txt");
    fs::write(
        &fixture.path,
        stored_zip_records(
            &[(b"guide.txt", b"new", 0)],
            Some((1_600_000_000, 0o100644)),
        ),
    )
    .unwrap();
    let parent = folder(&fixture);
    let existing = parent.join("guide.txt");
    fs::write(&existing, b"old").unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    workspace.start_extraction(&context);
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(1), &context);
    finish_job(&mut workspace);
    conflicts(&mut workspace).set(0, ConflictChoice::KeepBoth);
    workspace.extract_with_choices(&context);
    finish_job(&mut workspace);

    let copied_name = keep_both_name("guide", ".txt");
    let alert = workspace
        .extraction
        .metadata_review
        .as_ref()
        .unwrap()
        .native_alert(&parent, workspace.appearance, false);
    assert!(alert.detail.contains(&copied_name), "{}", alert.detail);
    let copied = parent.join(copied_name);
    assert!(!copied.exists());
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert_eq!(fs::read(copied).unwrap(), b"new");
    assert_eq!(fs::read(existing).unwrap(), b"old");
}

#[test]
fn canceling_an_extraction_preview_discards_a_queued_success() {
    let fixture = Fixture::new(b"guide.txt");
    let parent = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    // Extractions run as queued operations (#46).
    let tasks = hold_jobs(&mut workspace);
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    workspace.start_extraction(&context);
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(1), &context);
    let task = tasks.try_recv().unwrap();
    let Task::PreviewExtraction {
        document,
        selection,
        destination,
        options,
        ..
    } = task.task
    else {
        panic!("expected a preview request");
    };
    let preview = arcforge_core::archive::preview_extraction(
        &document.snapshot,
        &selection,
        &destination,
        &options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();

    workspace.cancel_extraction_job();
    tasks.send(Reply {
        ticket: task.ticket,
        result: Ok(Completed::ExtractionPreview(Box::new(preview))),
    });
    workspace.poll();
    assert!(workspace.extraction.metadata_review.is_none());
    assert!(workspace.extraction.request.is_none());
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Editing
    ));
    assert!(workspace.extraction.open);
    assert!(workspace.current.is_none());
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
}

#[test]
fn unavailable_native_review_leaves_explicit_ordinary_extraction_available() {
    let fixture = Fixture::new(b"guide.txt");
    let parent = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    workspace.start_extraction(&context);
    workspace.answer_extraction_metadata(
        NativeAlertAnswer::Unavailable("No alert backend".into()),
        &context,
    );
    assert!(workspace.current.is_none());
    assert!(!parent.join("guide.txt").exists());
    assert!(frame(&mut workspace).contains("The native metadata review is unavailable"));

    // Reopening the options permits a new native attempt, without the
    // previous backend error behind the new dialog.
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    workspace.start_extraction(&context);
    assert!(workspace.error.is_none());
    workspace.answer_extraction_metadata(
        NativeAlertAnswer::Unavailable("No alert backend".into()),
        &context,
    );
    workspace.start_extraction(&context);
    finish_job(&mut workspace);
    assert!(report(&workspace).metadata.is_none());
    assert_eq!(
        fs::read(parent.join("guide.txt")).unwrap(),
        b"Fixture preview\n"
    );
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

/// What counts is the first name below the destination: a drive is none.
#[test]
fn a_drive_or_a_parent_is_no_top_folder() {
    for (names, expected) in [
        (["C:/a.txt", "C:/b.txt"], TopLevel::Several),
        (["d/../a.txt", "d/b.txt"], TopLevel::Several),
        (
            ["C:/docs/a.txt", "/docs/b.txt"],
            TopLevel::One {
                name: "docs".into(),
                folder: true,
            },
        ),
        // One that leads out is left out.
        (
            ["docs/a.txt", "../b.txt"],
            TopLevel::One {
                name: "docs".into(),
                folder: true,
            },
        ),
    ] {
        let fixture = archive(&names.map(|name| (name.as_bytes(), &b"x"[..])));
        let workspace = open(&fixture);
        assert_eq!(
            workspace.extraction_top_level(ExtractionScope::All),
            expected,
            "{names:?}"
        );
    }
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
fn extraction_options_present_native_choices_and_do_not_write() {
    use super::super::row_menu::MenuEntry;

    let fixture = archive(&[(b"Project/a.txt", b"new")]);
    let out = folder(&fixture);
    let existing = out.join("a.txt");
    fs::write(&existing, b"old").unwrap();
    let source = fs::read(&fixture.path).unwrap();
    let size = egui::vec2(1100.0, 800.0);

    for (placement, flatten, initial, choices) in [
        (
            Placement::ExistingDirectory,
            false,
            "Ask",
            &["Ask", "Replace", "Replace if newer", "Keep both", "Skip"][..],
        ),
        (
            Placement::ExistingDirectory,
            false,
            "Merge",
            &["Merge", "Ask", "Keep both", "Skip"],
        ),
        (
            Placement::NewDirectory,
            true,
            "Keep both",
            &["Keep both", "Skip the later file"],
        ),
    ] {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut workspace = open(&fixture);
        workspace.set_native_context_menus(true);
        workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
        workspace.extraction.placement = placement;
        workspace.extraction.expanded = true;
        workspace.extraction.placement_chosen = true;
        workspace.extraction_defaults.flatten = flatten;
        let target = workspace.extraction.target();

        for pass in 0..2 {
            native_workspace_frame(&context, &mut workspace, size, pass, vec![]);
        }
        let ready = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
        let (label, _) = painted_text_rect(&ready, initial).expect("the option picker");
        click_workspace(
            &context,
            &mut workspace,
            size,
            label.center(),
            egui::PointerButton::Primary,
            3,
        );
        let menu = workspace
            .take_context_menu()
            .expect("the operating system should own the options");
        assert_eq!(menu.entries.len(), choices.len());
        for (entry, &expected) in menu.entries.iter().zip(choices) {
            assert!(matches!(entry, MenuEntry::Item {
                title, enabled: true, checked: Some(selected), radio: true, ..
            } if title == expected && *selected == (expected == initial)));
        }
        // Repeated names get a number unless the later file is skipped.
        let (picked, files) = if flatten {
            ("Skip the later file", ConflictChoice::Skip)
        } else {
            ("Keep both", ConflictChoice::KeepBoth)
        };
        let picked = choices.iter().position(|choice| *choice == picked).unwrap();
        workspace.answer_context_menu(Some(picked), &context);
        let defaults = &workspace.extraction_defaults;
        if initial == "Merge" {
            assert_eq!(defaults.folders, ConflictChoice::KeepBoth);
            assert_eq!(defaults.files, ConflictChoice::Stop);
        } else {
            assert_eq!(defaults.files, files);
            assert_eq!(defaults.folders, ConflictChoice::Merge);
        }
        assert!(matches!(
            workspace.extraction.state,
            ExtractionState::Editing
        ));
        assert_eq!(fs::read(&existing).unwrap(), b"old");
        assert_eq!(fs::read(&fixture.path).unwrap(), source);
        if placement == Placement::NewDirectory {
            assert!(!target.exists());
        }
        if initial == "Ask" && placement == Placement::ExistingDirectory {
            let ready = native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
            let update = ready.platform_output.accesskit_update.unwrap();
            let picker = update
                .nodes
                .into_iter()
                .find(|(_, node)| {
                    let label =
                        crate::row_menu::popup_name(context.os(), "If a file exists", "Keep both");
                    node.role() == egui::accesskit::Role::ComboBox
                        && node.label() == Some(label.as_str())
                        && node.value() == Some("Keep both")
                })
                .expect("accessible name and selected action")
                .0;
            assert_eq!(update.focus, picker);
            let space = |pressed| egui::Event::Key {
                key: egui::Key::Space,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            native_workspace_frame(
                &context,
                &mut workspace,
                size,
                7,
                vec![space(true), space(false)],
            );
            let menu = workspace
                .take_context_menu()
                .expect("Space opens the system menu");
            assert!(matches!(
                menu.entry(picked),
                Some(MenuEntry::Item {
                    checked: Some(true),
                    ..
                })
            ));
            workspace.answer_context_menu(None, &context);
            assert!(workspace.extraction.open);
            assert_eq!(
                workspace.extraction_defaults.files,
                ConflictChoice::KeepBoth
            );

            native_workspace_frame(
                &context,
                &mut workspace,
                size,
                8,
                vec![space(true), space(false)],
            );
            workspace
                .take_context_menu()
                .expect("the dismissed picker remains focused");
            workspace.close_extraction_sheet();
            workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
            workspace.answer_context_menu(Some(1), &context);
            workspace.extraction.expanded = true;
            assert_eq!(
                workspace.extraction_defaults.files,
                ConflictChoice::KeepBoth
            );

            let ready = native_workspace_frame(&context, &mut workspace, size, 9, vec![]);
            let (label, _) = painted_text_rect(&ready, "Keep both").expect("current file action");
            click_workspace(
                &context,
                &mut workspace,
                size,
                label.center(),
                egui::PointerButton::Primary,
                10,
            );
            workspace
                .take_context_menu()
                .expect("file choices in edit review");
            workspace.start_extraction(&context);
            assert!(workspace.extraction.metadata_review.is_some());
            workspace.answer_context_menu(Some(1), &context);
            assert_eq!(
                workspace.extraction_defaults.files,
                ConflictChoice::KeepBoth
            );
            assert_eq!(
                workspace.extraction.request.as_ref().unwrap().options.files,
                ConflictChoice::KeepBoth
            );
            assert_eq!(fs::read(&existing).unwrap(), b"old");
        }
    }
}

#[test]
fn escape_restores_conflict_button_for_space_and_enter() {
    let fixture = archive(&[(b"Project/a.txt", b"new"), (b"Project/b.txt", b"b")]);
    let out = folder(&fixture);
    fs::create_dir(out.join("Project")).unwrap();
    let existing = out.join("Project/a.txt");
    fs::write(&existing, b"old").unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    extract(&mut workspace, &context);
    let size = egui::vec2(1100.0, 680.0);
    for pass in 0..2 {
        native_workspace_frame(&context, &mut workspace, size, pass, vec![]);
    }
    let ready = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let (label, _) = painted_text_rect(&ready, "Choose…").unwrap();
    super::popup_buttons::dismiss_and_reopen_choice(&context, &mut workspace, size, label.center());
    assert_eq!(conflicts(&mut workspace).choice(0), None);
    assert_eq!(fs::read(existing).unwrap(), b"old");
    assert!(!out.join("Project/b.txt").exists());
}

#[test]
fn native_conflict_picker_applies_a_choice_without_writing_the_destination() {
    let fixture = archive(&[(b"Project/a.txt", b"new"), (b"Project/b.txt", b"b")]);
    let out = folder(&fixture);
    fs::create_dir(out.join("Project")).unwrap();
    let existing = out.join("Project/a.txt");
    fs::write(&existing, b"old").unwrap();
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = open(&fixture);
    workspace.set_native_context_menus(true);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    extract(&mut workspace, &context);
    assert_eq!(conflicts(&mut workspace).rows.len(), 1);

    let size = egui::vec2(1100.0, 680.0);
    for pass in 0..2 {
        native_workspace_frame(&context, &mut workspace, size, pass, vec![]);
    }
    let ready = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let (label, _) = painted_text_rect(&ready, "Choose…").expect("the conflict action control");
    click_workspace(
        &context,
        &mut workspace,
        size,
        label.center(),
        egui::PointerButton::Primary,
        3,
    );

    let menu = workspace
        .take_context_menu()
        .expect("the operating system should own the choices");
    use super::super::row_menu::MenuEntry;
    let keep_both = menu.entries.iter().position(|entry| {
        matches!(entry, MenuEntry::Item { title, enabled: true, .. } if title == "Keep both")
    }).expect("Keep both is available for an existing file");
    workspace.answer_context_menu(Some(keep_both), &context);
    assert_eq!(
        conflicts(&mut workspace).choice(0),
        Some(ConflictChoice::KeepBoth)
    );
    assert_eq!(fs::read(&existing).unwrap(), b"old");
    assert!(!out.join("Project/b.txt").exists());
    let ready = native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
    let picker = ready
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .into_iter()
        .find(|(_, node)| {
            let label =
                crate::row_menu::popup_name(context.os(), "Action for Project/a.txt", "Keep both");
            node.role() == egui::accesskit::Role::ComboBox
                && node.label() == Some(label.as_str())
                && node.value() == Some("Keep both")
        })
        .expect("the accessible conflict action for this file")
        .0;
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        7,
        vec![egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Focus,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: picker,
                data: None,
            },
        )],
    );
    let space = |pressed| egui::Event::Key {
        key: egui::Key::Space,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        8,
        vec![space(true), space(false)],
    );
    let menu = workspace.take_context_menu().unwrap();
    assert!(matches!(
        menu.entry(keep_both),
        Some(MenuEntry::Item {
            checked: Some(true),
            radio: true,
            ..
        })
    ));
    workspace.answer_context_menu(None, &context);
    assert_eq!(
        conflicts(&mut workspace).choice(0),
        Some(ConflictChoice::KeepBoth)
    );

    workspace.apply_conflict_step(
        ConflictStep::ShowChoices {
            row: 0,
            bounds: egui::Rect::from_min_max(menu.anchor, menu.anchor),
            button: egui::Id::unique("previous conflict"),
        },
        &context,
    );
    assert!(workspace.take_context_menu().is_some());
    workspace.apply_conflict_step(ConflictStep::Back, &context);
    extract(&mut workspace, &context);
    workspace.answer_context_menu(Some(keep_both), &context);
    assert_eq!(conflicts(&mut workspace).choice(0), None);
    assert_eq!(fs::read(&existing).unwrap(), b"old");
    assert!(!out.join("Project/b.txt").exists());
}

#[test]
fn native_conflict_review_retains_its_rows_and_rejects_an_older_review_answer() {
    use ExtractionConflictAction as Action;

    let fixture = archive(&[(b"Project/a.txt", b"new a"), (b"Project/b.txt", b"new b")]);
    let original = fs::read(&fixture.path).unwrap();
    let out = folder(&fixture);
    fs::create_dir(out.join("Project")).unwrap();
    let a = out.join("Project/a.txt");
    let b = out.join("Project/b.txt");
    fs::write(&a, b"old a").unwrap();
    fs::write(&b, b"old b").unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.set_native_extraction_conflicts_attached(true);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    extract(&mut workspace, &context);

    let review = workspace.native_extraction_conflicts().unwrap();
    let serial = review.rows.serial;
    let initial_request = workspace.request;
    assert_eq!(review.rows.count, 2);
    assert_eq!(review.rows.row(0).unwrap().path, "Project/a.txt");
    assert!(review.rows.row(2).is_none());
    assert_eq!(review.rows.row(0).unwrap().choice, None);
    assert!(!review.can_continue);
    assert!(!frame(&mut workspace).contains("Choose what to do with each one"));

    workspace.answer_native_extraction_conflict(serial, Action::Continue, &context);
    workspace.answer_native_extraction_conflict(
        serial,
        Action::ApplyToAll(ConflictChoice::KeepBoth),
        &context,
    );
    let edited = workspace.native_extraction_conflicts().unwrap();
    assert_eq!(edited.chosen, 2);
    assert!(edited.can_continue);
    assert_eq!(
        edited.rows.row(1).unwrap().choice,
        Some(ConflictChoice::KeepBoth)
    );
    assert_eq!(
        review.rows.row(1).unwrap().choice,
        Some(ConflictChoice::KeepBoth)
    );
    assert_ne!(edited.rows.revision, review.rows.revision);

    workspace.answer_native_extraction_conflict(serial, Action::Back, &context);
    extract(&mut workspace, &context);
    // A held extraction can reuse the worker request when the review changes.
    let active_request = std::mem::replace(&mut workspace.request, initial_request);
    let current = workspace.native_extraction_conflicts().unwrap();
    assert_ne!(current.rows.serial, serial);
    workspace.answer_native_extraction_conflict(serial, Action::Cancel, &context);
    workspace.answer_native_extraction_conflict(
        serial,
        Action::ApplyToAll(ConflictChoice::Replace),
        &context,
    );
    assert_eq!(workspace.native_extraction_conflicts().unwrap().chosen, 0);
    workspace.request = active_request;
    workspace.answer_native_extraction_conflict(current.rows.serial, Action::Cancel, &context);
    assert!(workspace.native_extraction_conflicts().is_none());
    assert_eq!(fs::read(a).unwrap(), b"old a");
    assert_eq!(fs::read(b).unwrap(), b"old b");
    assert_eq!(fs::read_dir(out.join("Project")).unwrap().count(), 2);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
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

/// D01–D09. A directory takes the last filename after two separate decisions.
#[cfg(target_os = "macos")]
#[test]
fn macos_field_notes_rechecks_only_the_late_directory_before_writing() {
    let fixture = Fixture::new(b"unused.txt");
    let source = stored_zip_records(
        &[
            (b"Illustrations/Alpine lake.png", b"lake", 0),
            (b"Illustrations/Blue hour.png", b"blue", 0),
            (b"Illustrations/First light.png", b"light", 0),
            (b"Illustrations/Unselected.png", b"leave out", 0),
        ],
        Some((1_700_000_000, 0o100644)),
    );
    fs::write(&fixture.path, &source).unwrap();
    let out = folder(&fixture);
    let pictures = out.join("Illustrations");
    fs::create_dir(&pictures).unwrap();
    let lake = pictures.join("Alpine lake.png");
    let blue = pictures.join("Blue hour.png");
    let late = pictures.join("First light.png");
    fs::write(&lake, b"prior lake").unwrap();
    fs::write(&blue, b"older blue").unwrap();
    fs::File::open(&blue)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000))
        .unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.selected_entries = BTreeSet::from([0, 1, 2]);
    workspace.review_extraction_parent(ExtractionScope::Selected, out.clone(), false);
    extract(&mut workspace, &context);
    let list = conflicts(&mut workspace);
    assert_eq!(list.rows.len(), 2);
    for row in 0..2 {
        let choice = match list.item(row).path.as_str() {
            "Illustrations/Alpine lake.png" => ConflictChoice::KeepBoth,
            "Illustrations/Blue hour.png" => ConflictChoice::KeepNewer,
            path => panic!("Unexpected conflict {path}"),
        };
        list.set(row, choice);
    }
    assert!(list.complete());
    fs::create_dir(&late).unwrap();
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    finish_job(&mut workspace);
    if workspace.extraction.recheck {
        frame(&mut workspace);
        finish_job(&mut workspace);
    }
    let list = conflicts(&mut workspace);
    assert_eq!(list.rows.len(), 1);
    assert_eq!(list.item(0).path, "Illustrations/First light.png");
    assert!(!allowed(list.item(0)).contains(&ConflictChoice::Replace));
    assert_eq!(fs::read(&blue).unwrap(), b"older blue");
    assert_eq!(fs::read_dir(&pictures).unwrap().count(), 3);
    list.set(0, ConflictChoice::KeepBoth);
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    finish_job(&mut workspace);
    let result = report(&workspace);
    assert_eq!(result.status, ExtractionStatus::Completed);
    assert_eq!(result.kept_both.len(), 2);
    assert_eq!(result.replaced.len(), 1);
    assert_eq!(fs::read(&lake).unwrap(), b"prior lake");
    assert_eq!(
        fs::read(pictures.join("Alpine lake 2.png")).unwrap(),
        b"lake"
    );
    assert_eq!(fs::read(&blue).unwrap(), b"blue");
    assert!(fs::read_dir(&late).unwrap().next().is_none());
    assert_eq!(
        fs::read(pictures.join("First light 2.png")).unwrap(),
        b"light"
    );
    assert_eq!(fs::read_dir(&pictures).unwrap().count(), 5);
    assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
}

/// Two entries of an archive can have one name (#990). The second one gets a
/// number, and nothing is asked (#1059).
#[test]
fn two_items_with_one_name_are_extracted_without_a_question() {
    let context = egui::Context::default();
    for into_new_folder in [false, true] {
        let mut entries: Vec<(&[u8], &[u8])> = vec![
            (b"Docs/a.txt", b"first"),
            (b"Docs/a.txt", b"second"),
            (b"Docs/b.txt", b"b"),
        ];
        // The form proposes a new folder for several top-level items.
        if into_new_folder {
            entries.push((b"c.txt", b"c"));
        }
        let fixture = archive(&entries);
        let parent = folder(&fixture);
        let mut workspace = open(&fixture);
        workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
        assert_eq!(
            workspace.extraction.placement == Placement::NewDirectory,
            into_new_folder
        );
        let out = if into_new_folder {
            workspace.extraction.destination.clone()
        } else {
            parent
        };
        extract(&mut workspace, &context);

        let report = report(&workspace);
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert_eq!(report.changed_names.len(), 1);
        assert_eq!(fs::read(out.join("Docs/a.txt")).unwrap(), b"first");
        assert_eq!(fs::read(out.join("Docs/a (1).txt")).unwrap(), b"second");
        assert_eq!(fs::read(out.join("Docs/b.txt")).unwrap(), b"b");
        let text = frame(&mut workspace);
        assert!(text.contains("1 new name"), "{text}");
        let (_, entry) = workspace.activity.entries().last().unwrap();
        assert!(
            entry.report.contains("New name: Docs/a.txt → a (1).txt"),
            "{}",
            entry.report
        );
    }
}

/// The scene of the native captures, which differs between systems.
#[cfg(feature = "native-capture")]
#[test]
fn the_new_names_scene_shows_what_this_system_cannot_write() {
    use crate::native_capture::ReadyScene;
    use std::time::{Duration, Instant};
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    let folder = fixture.directory.join("Storage scene fixtures");
    fs::create_dir(&folder).unwrap();
    fs::write(
        folder.join("New names.zip"),
        include_bytes!("../../../../tests/fixtures/extraction-names.zip"),
    )
    .unwrap();
    let saved = fixture.directory.join("saved.zip");
    let mut workspace = opened_workspace(&fixture, &context);
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut pass = 0;
    let view = loop {
        pass += 1;
        let size = egui::vec2(1280.0, 800.0);
        native_workspace_frame(&context, &mut workspace, size, pass, vec![]);
        finish_job(&mut workspace);
        let mut observed = workspace.prepare_new_names_capture(&context, &saved);
        // A slow computer draws more frames before the extraction is over.
        for _ in 0..3 {
            if matches!(observed, Ok(None)) {
                observed = workspace.prepare_new_names_capture(&context, &saved);
            }
        }
        match observed {
            Ok(Some(ReadyScene::NewNames(view))) => break view,
            Ok(Some(other)) => panic!("unexpected scene {other:?}"),
            Ok(None) => assert!(Instant::now() < deadline, "{}", workspace.status),
            Err(error) => panic!("{error}"),
        }
    };
    let mut names = vec!["New name: Field guide/Map.txt → Map (1).txt"];
    if cfg!(windows) {
        names.push("New name: Field guide/What's new?.txt → What's new_.txt");
    }
    if cfg!(any(windows, target_os = "macos")) {
        names.push("New name: photos → Photos");
        names.push("New name: Readme.txt → Readme (1).txt");
    }
    let mut shown: Vec<&str> = view
        .report
        .iter()
        .map(String::as_str)
        .filter(|line| line.starts_with("New name: "))
        .collect();
    shown.sort_unstable();
    names.sort_unstable();
    assert_eq!(shown, names);
    assert_eq!(view.title, "Activity");
    assert_eq!(view.row[..2], ["Extract", "New names.zip"]);
    let count = match names.len() {
        1 => " · 1 new name".to_owned(),
        count => format!(" · {count} new names"),
    };
    assert!(view.row[2].contains(&count), "{}", view.row[2]);
    assert_eq!(
        fs::read(folder.join(&view.folder).join("Field guide/Map (1).txt")).unwrap(),
        b"The new map.\n"
    );
}

/// The scenes of the native captures with a file of the archive missing, and
/// with a damaged file in an archive that ends too early.
#[cfg(feature = "native-capture")]
#[test]
fn the_unread_report_scenes_name_what_is_missing() {
    use crate::native_capture::{ReadyScene, Scene};
    use std::time::{Duration, Instant};
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    let folder = fixture
        .directory
        .join("Storage scene fixtures/Missing VPK file");
    fs::create_dir_all(&folder).unwrap();
    let samples = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../research/game-archives/fixtures");
    for (sample, name) in [
        ("v1_dir.vpk", "Field kit_dir.vpk"),
        ("v1_000.vpk", "Field kit_000.vpk"),
    ] {
        fs::copy(samples.join(sample), folder.join(name)).unwrap();
    }
    let damaged = folder.with_file_name("Damaged archive");
    fs::create_dir(&damaged).unwrap();
    let sample = samples.join("../../../tests/fixtures/arj/method1.arj");
    let mut bytes = fs::read(sample).unwrap();
    bytes.truncate(3_030);
    bytes[2_000] ^= 1;
    fs::write(damaged.join("Field notes.arj"), bytes).unwrap();
    let saved = fixture.directory.join("saved.zip");
    let mut workspace = opened_workspace(&fixture, &context);
    let answers = std::rc::Rc::new(std::cell::RefCell::new(None));
    let presenter = answers.clone();
    workspace.set_native_alerts(Box::new(move |_, _| {
        crate::answer_from_callback(|callback| {
            assert!(presenter.borrow_mut().replace(callback).is_none());
            Ok(())
        })
    }));
    let mut pass = 0;
    let mut report = |workspace: &mut ArchiveWorkspace, scene| {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            pass += 1;
            let size = egui::vec2(1280.0, 800.0);
            finish_job(workspace);
            workspace.service_native_picker(&NoNativeParent, &context);
            native_workspace_frame(&context, workspace, size, pass, vec![]);
            match workspace.prepare_unread_report_capture(scene, &context, &saved) {
                Ok(Some(ReadyScene::UnreadReport(report))) => break report,
                Ok(Some(other)) => panic!("unexpected scene {other:?}"),
                Ok(None) => assert!(Instant::now() < deadline, "{}", workspace.status),
                Err(error) => panic!("{error}"),
            }
        }
    };
    let missing = report(&mut workspace, Scene::ExtractUnreadReport);
    {
        let report = missing;
        assert_eq!((report.files_written, report.unread), (2, 2));
        assert_eq!(report.alert.question, "Some files were not extracted");
        assert_eq!(report.alert.kind, "warning");
        assert_eq!(report.alert.default_button, "Done");
        let detail = &report.alert.detail;
        for text in [
            "2 files could not be read and were left out",
            "“Field kit_001.vpk”, which is missing",
            "2 of 4 planned entries completed",
        ] {
            assert!(detail.contains(text), "{detail}");
        }
        assert!(!detail.contains("skipped"), "{detail}");
        assert!(
            report.status.ends_with("2 files could not be read"),
            "{}",
            report.status
        );
        let output = folder.join("Field kit_dir-extracted");
        assert!(output.join("text/readme.txt").is_file());
        assert!(!output.join("data").exists());
    }
    answers.borrow_mut().take().unwrap()(NativeAlertAnswer::Cancel);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(!workspace.extraction.open);

    let report = report(&mut workspace, Scene::ExtractDamagedReport);
    assert_eq!((report.files_written, report.unread), (1, 1));
    assert_eq!(report.alert.question, "Some files were not extracted");
    assert_eq!(report.alert.kind, "warning");
    let detail = &report.alert.detail;
    for text in [
        "1 file could not be read and was left out",
        "“noise.bin” is damaged and was left out: ",
        "The archive is damaged: ",
        "1 of 2 planned entries completed",
    ] {
        assert!(detail.contains(text), "{detail}");
    }
    assert!(
        report.status.contains("1 file could not be read"),
        "{}",
        report.status
    );
    let output = damaged.join("Field notes-extracted");
    let files = fs::read_dir(&output).unwrap();
    let files: Vec<_> = files.map(|file| file.unwrap().file_name()).collect();
    assert_eq!(files, ["text.txt"]);

    answers.borrow_mut().take().unwrap()(NativeAlertAnswer::Cancel);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(!workspace.extraction.open);
}

/// A new name never touches what is there, so there is nothing to ask. The
/// list is for the archive's own names.
#[test]
fn a_new_name_goes_past_what_is_in_the_folder() {
    for files in [ConflictChoice::Stop, ConflictChoice::Replace] {
        let fixture = archive(&[(b"a.txt", b"first"), (b"a.txt", b"second")]);
        let out = folder(&fixture);
        fs::write(out.join("a (1).txt"), b"mine").unwrap();
        let context = egui::Context::default();
        let mut workspace = open(&fixture);
        workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
        workspace.extraction.placement = Placement::ExistingDirectory;
        workspace.extraction_defaults.files = files;
        extract(&mut workspace, &context);
        assert_eq!(report(&workspace).status, ExtractionStatus::Completed);
        assert_eq!(names(&out), ["a (1).txt", "a (2).txt", "a.txt"]);
        assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"first");
        assert_eq!(fs::read(out.join("a (1).txt")).unwrap(), b"mine");
        assert_eq!(fs::read(out.join("a (2).txt")).unwrap(), b"second");
    }
}

/// An existing item is asked about as before, and only it has a row.
#[test]
fn the_list_has_no_row_for_a_new_name() {
    let fixture = archive(&[
        (b"a.txt", b"first"),
        (b"a.txt", b"second"),
        (b"b.txt", b"b"),
    ]);
    let out = folder(&fixture);
    fs::write(out.join("b.txt"), b"mine").unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    extract(&mut workspace, &context);
    let list = conflicts(&mut workspace);
    assert_eq!(list.rows.len(), 1);
    assert_eq!(list.item(0).path, "b.txt");
    assert!(list.summary().contains("1 new name"), "{}", list.summary());
    assert_eq!(names(&out), ["b.txt"]);
    list.apply_to_all(ConflictChoice::Skip);
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    finish_job(&mut workspace);
    assert_eq!(report(&workspace).status, ExtractionStatus::Completed);
    assert_eq!(names(&out), ["a (1).txt", "a.txt", "b.txt"]);
    assert_eq!(fs::read(out.join("b.txt")).unwrap(), b"mine");
}

/// No new name makes a path fit that leaves the folder. Its file is left out,
/// and the alert says so.
#[test]
fn a_path_out_of_the_folder_is_left_out_without_a_list() {
    let fixture = archive(&[(b"a.txt", b"a"), (b"../b.txt", b"b")]);
    let out = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    extract(&mut workspace, &context);
    assert!(!matches!(
        workspace.extraction.state,
        ExtractionState::Conflicts(_)
    ));
    assert_eq!(names(&out), ["a.txt"]);
    assert!(!out.with_file_name("b.txt").exists());
    let report = report(&workspace);
    assert_eq!(
        crate::extraction_report::heading(report),
        "Some files were not extracted"
    );
    let lines = crate::extraction_report::counts_lines(report);
    let missing = "1 item was not created. Activity says why.".to_owned();
    assert!(lines.contains(&missing), "{lines:?}");
}

fn late_background_conflict(
    context: &egui::Context,
) -> (
    Fixture,
    PathBuf,
    ArchiveWorkspace,
    HeldJobs,
    arcforge_core::jobs::JobId,
) {
    let fixture = archive(&[(b"Project/a.txt", b"new"), (b"Project/b.txt", b"b")]);
    let out = folder(&fixture);
    fs::create_dir(out.join("Project")).unwrap();
    fs::write(out.join("Project/a.txt"), b"old").unwrap();
    let mut workspace = open(&fixture);
    workspace.set_native_extraction_progress_attached(true);
    workspace.set_native_extraction_conflicts_attached(true);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    extract(&mut workspace, context);
    conflicts(&mut workspace).apply_to_all(ConflictChoice::Replace);

    let tasks = hold_jobs(&mut workspace);
    workspace.apply_conflict_step(ConflictStep::Extract, context);
    let write = tasks.try_recv().expect("the write was queued");
    assert!(matches!(write.task, Task::Extract { .. }));
    let id = tasks.job(write.ticket);
    let serial = workspace.native_extraction_progress().unwrap().serial;
    workspace.background_native_extraction_progress(serial, context);
    assert!(!workspace.extraction.open);

    fs::write(out.join("Project/b.txt"), b"theirs").unwrap();
    tasks.run(&write, context);
    (fixture, out, workspace, tasks, id)
}

#[test]
fn stopping_a_background_extraction_records_cancellation_even_with_a_buffered_question() {
    use arcforge_core::activity::ActivityOutcome;

    for rechecks in [false, true] {
        let context = egui::Context::default();
        let (_fixture, out, mut workspace, tasks, id) = late_background_conflict(&context);
        if rechecks {
            workspace.poll();
            workspace.review_background_extraction(id, &context);
            let check = tasks.try_recv().expect("the destination recheck began");
            tasks.run(&check, &context);
        }
        workspace.cancel_operation(id);
        workspace.poll();

        assert!(workspace.operations.is_idle());
        assert!(!workspace.extraction.open);
        let entries = workspace.activity.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].1.outcome, ActivityOutcome::Canceled);
        assert_eq!(fs::read(out.join("Project/a.txt")).unwrap(), b"old");
        assert_eq!(fs::read(out.join("Project/b.txt")).unwrap(), b"theirs");
    }
}

#[test]
fn a_background_extraction_that_needs_its_password_waits_for_the_original_archive() {
    use super::archive_passwords::corpus;

    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, corpus::corpus("7zip-aes256.zip")).unwrap();
    background_extraction_password(&fixture, corpus::payload);
}

#[test]
fn a_background_7z_extraction_rejects_a_wrong_password_before_opening_outputs() {
    let (fixture, payload) = encrypted_7z();
    background_extraction_password(&fixture, |_| payload.to_vec());
}

fn encrypted_7z() -> (Fixture, &'static [u8]) {
    use super::archive_passwords::CORPUS_PASSWORD;
    use arcforge_core::archive::sevenz::SevenZipWriteOptions;
    use arcforge_core::archive::{
        ArchivePassword, CreateFormat, CreateOptions, InputLimits, NewArchiveEncryption,
        StreamLimits, create_archive_encrypted, plan_new_archive_inputs,
    };

    let mut fixture = Fixture::new(b"unused.txt");
    let payload = b"A synthetic encrypted extraction fixture.\n";
    let input = fixture.directory.join("note.txt");
    fs::write(&input, payload).unwrap();
    fixture.path = fixture.directory.join("fixture.7z");
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(&[input], &InputLimits::default(), &cancel).unwrap();
    create_archive_encrypted(
        &inputs,
        &fixture.path,
        &CreateOptions {
            format: CreateFormat::SevenZip(SevenZipWriteOptions::default()),
            ..CreateOptions::default()
        },
        Some(&NewArchiveEncryption {
            password: ArchivePassword::new(CORPUS_PASSWORD.into()).unwrap(),
            encrypt_names: false,
        }),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    (fixture, payload)
}

fn background_extraction_password(fixture: &Fixture, expected: impl FnOnce(&str) -> Vec<u8>) {
    use super::archive_passwords::{CORPUS_PASSWORD, prompt};
    use arcforge_core::activity::ActivityOutcome;
    use arcforge_core::archive::{ArchivePassword, PasswordStatus};
    use arcforge_core::jobs::JobState;

    let out = folder(fixture);
    let context = egui::Context::default();
    let mut workspace = open(fixture);
    let asked = prompt(
        &mut workspace,
        &[None, Some(("wrong", "")), Some((CORPUS_PASSWORD, ""))],
    );
    let document = workspace.document.clone().unwrap();
    let selected = document
        .snapshot
        .entries
        .iter()
        .find(|entry| entry.encrypted && !entry.is_directory)
        .unwrap();
    let entry = selected.id;
    let name = selected.name.display.clone();
    document
        .snapshot
        .unlock(
            &ArchivePassword::new(CORPUS_PASSWORD.into()).unwrap(),
            Some(entry),
            &CancellationToken::new(),
        )
        .unwrap();
    workspace.selected_entries.insert(entry);
    workspace.set_native_extraction_progress_attached(true);
    workspace.review_extraction_parent(ExtractionScope::Selected, out.clone(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction.placement_chosen = true;
    let tasks = hold_jobs_with_running_limit(&mut workspace, 1);
    start_default_extraction(&mut workspace, &context);
    let write = tasks.try_recv().expect("the write was queued");
    let id = tasks.job(write.ticket);
    let serial = workspace.native_extraction_progress().unwrap().serial;
    workspace.background_native_extraction_progress(serial, &context);
    assert!(!workspace.extraction.open);

    // The pinned document can lose its password between the UI's check and
    // the reader opening the encrypted member.
    document.snapshot.forget_password();
    tasks.run(&write, &context);
    workspace.poll();

    assert!(fs::read_dir(&out).unwrap().next().is_none());
    assert!(workspace.password_prompt.is_none());
    assert_eq!(
        workspace.operations.state(id),
        Some(JobState::WaitingForInput)
    );
    assert!(workspace.operations.has_extraction_question(id));
    let other = archive(&[(b"another.txt", b"another archive")]);
    workspace.open(other.path.clone(), &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        other.path
    );
    assert!(workspace.operations.has_extraction_question(id));

    // The ZIP provider may accept a tentative password until the next
    // read. It must keep the session-only prompt even with a Keychain.
    #[cfg(target_os = "macos")]
    let keychain = {
        use arcforge_core::archive::credentials::{MemoryStore, RememberedPasswords, StoreKind};
        let memory = Arc::new(MemoryStore::new(StoreKind::Keychain));
        if fixture.path.extension().is_some_and(|ext| ext == "zip") {
            assert!(!document.snapshot.verifies_extraction_password());
            workspace.set_credential_store(RememberedPasswords::new(memory.clone()));
        }
        memory
    };
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let other_test = tasks
        .try_recv()
        .expect("the other archive can start a test");
    let other_job = tasks.job(other_test.ticket);
    assert_ne!(other_job, id);
    workspace.review_background_extraction(id, &context);
    workspace.service_password_prompt(&NoNativeParent, &context);
    assert!(tasks.try_recv().is_err(), "Cancel has no password to check");
    assert!(workspace.operations.has_extraction_question(id));

    workspace.review_background_extraction(id, &context);
    workspace.service_password_prompt(&NoNativeParent, &context);
    assert_eq!(
        workspace.operations.state(other_job),
        Some(JobState::Running)
    );
    assert_eq!(workspace.operations.state(id), Some(JobState::Queued));
    assert!(
        tasks.try_recv().is_err(),
        "password checks obey the worker limit"
    );
    tasks.run(&other_test, &context);
    workspace.poll();
    let wrong = tasks
        .try_recv()
        .expect("the wrong password reaches the extraction job");
    let Task::Unlock {
        document: pinned, ..
    } = &wrong.task
    else {
        panic!("the extraction job checks the supplied password first");
    };
    assert!(Arc::ptr_eq(pinned, &document));
    assert_eq!(tasks.job(wrong.ticket), id);
    tasks.run(&wrong, &context);
    workspace.poll();
    assert!(workspace.operations.has_extraction_question(id));
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Missing);
    assert!(workspace.password_prompt.is_none());
    assert!(fs::read_dir(&out).unwrap().next().is_none());

    workspace.review_background_extraction(id, &context);
    workspace.service_password_prompt(&NoNativeParent, &context);
    let correct = tasks
        .try_recv()
        .expect("the same job checks the corrected password");
    assert_eq!(tasks.job(correct.ticket), id);
    tasks.run(&correct, &context);
    workspace.poll();

    let resumed = tasks
        .try_recv()
        .expect("the verified password resumes extraction");
    assert_eq!(tasks.job(resumed.ticket), id);
    assert!(matches!(resumed.task, Task::Extract { .. }));
    tasks.run(&resumed, &context);
    workspace.poll();

    let shown = asked.lock().unwrap();
    assert_eq!(shown.len(), 3);
    let heading = format!(
        "Enter the password for “{}”.",
        fixture.path.file_name().unwrap().to_str().unwrap()
    );
    assert!(shown.iter().all(|request| request.heading == heading));
    assert!(shown[2].retry);
    assert!(shown.iter().all(|request| request.remember.is_none()));
    #[cfg(target_os = "macos")]
    assert!(keychain.calls().is_empty());
    assert_eq!(fs::read(out.join(&name)).unwrap(), expected(&name));
    assert_eq!(workspace.activity.entries().len(), 2);
    assert!(
        workspace
            .activity
            .entries()
            .iter()
            .all(|(_, entry)| entry.outcome == ActivityOutcome::Completed)
    );
    let open = workspace.document.as_ref().unwrap();
    assert_eq!(open.snapshot.path(), other.path);
    assert_ne!(open.snapshot.password_status(), PasswordStatus::Checked);
    assert!(workspace.operations.is_idle());
}

#[test]
fn a_late_conflict_waits_for_the_background_extraction_in_activity() {
    finish_background_conflict(false);
}

#[test]
fn windows_stop_after_a_background_write_keeps_the_completed_result_and_new_document() {
    finish_background_conflict(true);
}

fn finish_background_conflict(stop_after_write: bool) {
    use crate::forms::FormWindow;
    use arcforge_core::jobs::JobState;
    use arcforge_form::{Control, FormEvent};

    let context = egui::Context::default();
    let (_fixture, out, mut workspace, tasks, id) = late_background_conflict(&context);
    workspace.windows_workspace = stop_after_write;
    workspace.poll();

    assert_eq!(fs::read(out.join("Project/a.txt")).unwrap(), b"old");
    assert_eq!(fs::read(out.join("Project/b.txt")).unwrap(), b"theirs");
    assert!(workspace.toolbar_state().can_open);
    assert_eq!(
        workspace.operations.state(id),
        Some(JobState::WaitingForInput)
    );

    let other = archive(&[(b"another.txt", b"another archive")]);
    workspace.open(other.path.clone(), &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        other.path
    );

    workspace.open_activity(None);
    let form = workspace.form(FormWindow::Activity, &context).unwrap();
    let row = &form.pages[0].rows[0];
    let Control::Table(table) = &row.control else {
        panic!("Activity is a table");
    };
    let row_key = row.key;
    let selection = Some(table.rows[0].key);
    workspace.apply_form_event(
        FormWindow::Activity,
        FormEvent::Select {
            row: row_key,
            item: selection,
        },
        &context,
    );
    let form = workspace.form(FormWindow::Activity, &context).unwrap();
    let Control::Table(table) = &form.pages[0].rows[0].control else {
        panic!("Activity is a table");
    };
    let review = table
        .buttons
        .iter()
        .find(|button| button.title == "Review…")
        .unwrap();
    assert!(review.enabled);
    let open_review = FormEvent::TableButton {
        row: row_key,
        button: review.key,
        item: selection,
    };
    workspace.extraction.open = true;
    let form = workspace.form(FormWindow::Activity, &context).unwrap();
    let Control::Table(table) = &form.pages[0].rows[0].control else {
        panic!("Activity is a table");
    };
    assert!(
        !table
            .buttons
            .iter()
            .find(|button| button.key == review.key)
            .unwrap()
            .enabled
    );
    workspace.extraction.open = false;
    workspace.apply_form_event(FormWindow::Activity, open_review.clone(), &context);
    let check = tasks
        .try_recv()
        .expect("review checks the original destination again");
    assert_eq!(tasks.job(check.ticket), id);
    tasks.run(&check, &context);
    workspace.poll();

    let review = workspace.native_extraction_conflicts().unwrap();
    assert_eq!(review.rows.count, 1);
    assert_eq!(review.rows.row(0).unwrap().path, "Project/b.txt");
    // A Revert that was already running can finish during this review.
    let document = workspace.document.clone().unwrap();
    workspace.finish_revert(
        document.clone(),
        workspace.rows.clone(),
        &document.snapshot.metadata_revision,
    );
    assert_eq!(
        workspace.native_extraction_conflicts().unwrap().rows.serial,
        review.rows.serial
    );
    workspace.answer_native_extraction_conflict(
        review.rows.serial,
        ExtractionConflictAction::Back,
        &context,
    );
    assert!(workspace.native_extraction_conflicts().is_none());
    workspace.apply_form_event(FormWindow::Activity, open_review, &context);
    let reopened = workspace.native_extraction_conflicts().unwrap();
    assert_ne!(review.rows.serial, reopened.rows.serial);
    workspace.answer_native_extraction_conflict(
        review.rows.serial,
        ExtractionConflictAction::ApplyToAll(ConflictChoice::Replace),
        &context,
    );
    assert_eq!(workspace.native_extraction_conflicts().unwrap().chosen, 0);
    workspace.answer_native_extraction_conflict(
        reopened.rows.serial,
        ExtractionConflictAction::Choose {
            row: 0,
            choice: ConflictChoice::KeepBoth,
        },
        &context,
    );
    workspace.answer_native_extraction_conflict(
        reopened.rows.serial,
        ExtractionConflictAction::Continue,
        &context,
    );
    let resumed = tasks.try_recv().expect("answers resume the original write");
    assert_eq!(tasks.job(resumed.ticket), id);
    assert!(!workspace.extraction.open);
    tasks.run(&resumed, &context);
    if stop_after_write {
        // The worker has published the files, but the UI has yet to
        // consume its terminal report. This is the last possible Stop.
        workspace.stop_operation(id);
    }
    workspace.poll();

    assert!(workspace.operations.is_idle());
    let entries = workspace.activity.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].1.outcome,
        arcforge_core::activity::ActivityOutcome::Completed
    );
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        other.path
    );
    assert_eq!(fs::read(out.join("Project/a.txt")).unwrap(), b"new");
    assert_eq!(fs::read(out.join("Project/b.txt")).unwrap(), b"theirs");
    assert_eq!(
        fs::read(out.join("Project").join(keep_both_name("b", ".txt"))).unwrap(),
        b"b"
    );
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
    assert!(text.contains("Folder exists"), "{text}");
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
        workspace.status.contains("Extraction canceled"),
        "{}",
        workspace.status
    );
    assert_eq!(names(&out), ["a.txt"]);
}

#[test]
fn a_flat_extraction_into_a_new_folder_numbers_repeated_names() {
    let fixture = archive(&[(b"x/a.txt", b"x"), (b"y/a.txt", b"y")]);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);
    workspace.extraction_defaults.flatten = true;
    let destination = workspace.extraction.destination.clone();
    workspace.extraction.expanded = true;
    let text = frame(&mut workspace);
    assert!(text.contains("If names repeat"), "{text}");
    extract(&mut workspace, &context);
    assert_eq!(report(&workspace).status, ExtractionStatus::Completed);
    assert_eq!(names(&destination), ["a (1).txt", "a.txt"]);

    fs::remove_dir_all(&destination).unwrap();
    workspace.extraction.state = ExtractionState::Editing;
    workspace.extraction_defaults.files = ConflictChoice::Skip;
    extract(&mut workspace, &context);
    assert_eq!(report(&workspace).status, ExtractionStatus::Completed);
    assert_eq!(names(&destination), ["a.txt"]);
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

/// A review from the core for an existing folder, with what it warns about.
fn reviewed(
    destination: &Path,
    items: Vec<arcforge_core::archive::PreviewItem>,
    metadata: bool,
    warning: &str,
) -> arcforge_core::archive::ExtractionPreview {
    let blocked = items
        .iter()
        .filter(|item| matches!(item.action, OutputAction::Blocked { .. }))
        .count() as u64;
    arcforge_core::archive::ExtractionPreview {
        snapshot_id: "snapshot".into(),
        metadata_revision: "revision".into(),
        destination: destination.to_string_lossy().into_owned(),
        placement: Placement::ExistingDirectory,
        created: 1,
        creations: Vec::new(),
        items,
        blocked,
        changed_names: Vec::new(),
        guessed_names: Vec::new(),
        relative_paths: 0,
        total_bytes: 3,
        metadata: metadata.then(Vec::new),
        metadata_policy: None,
        single_top_level: None,
        warnings: vec![warning.into()],
        apple_double: Vec::new(),
    }
}

#[test]
fn the_review_shows_why_an_item_cannot_be_replaced() {
    let fixture = archive(&[(b"target", b"new")]);
    let out = folder(&fixture);
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    let warning = "No protected folder for extraction staging on the file system of \"out\"";
    let item = arcforge_core::archive::PreviewItem {
        #[cfg(target_os = "macos")]
        observed: None,
        entry_id: Some(0),
        path: "target".into(),
        directory: false,
        existing: Some(ExistingKind::File),
        action: OutputAction::Blocked {
            reason: BlockReason::StageUnavailable,
        },
    };
    workspace.apply_extraction_preview(reviewed(&out, vec![item.clone()], false, warning));

    // Replace cannot be done safely, so it is not offered.
    assert_eq!(
        allowed(&item),
        [ConflictChoice::KeepBoth, ConflictChoice::Skip]
    );
    assert!(!conflicts(&mut workspace).any_allows(ConflictChoice::Replace));
    let text = frame(&mut workspace);
    assert!(text.contains("1 item already exists in “out”"), "{text}");
    assert!(text.contains(warning), "{text}");

    // The native metadata review carries the same warning.
    workspace.apply_extraction_preview(reviewed(&out, Vec::new(), true, warning));
    let alert = workspace
        .extraction
        .metadata_review
        .as_ref()
        .expect("a metadata review")
        .native_alert(&out, workspace.appearance, false);
    assert!(alert.detail.contains(warning), "{}", alert.detail);
}

/// The TAR that macOS tar made of a folder with metadata (#494).
fn macos_tar_fixture() -> Fixture {
    let mut fixture = Fixture::new(b"placeholder.txt");
    fixture.path = fixture.directory.join("macos.tar.gz");
    let hex: String = include_str!("../../../../tests/fixtures/bsdtar-3.5.3-macos-appledouble.hex")
        .split_whitespace()
        .collect();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    fs::write(&fixture.path, bytes).unwrap();
    fixture
}

/// A TAR from macOS tar (#494) holds `._name` AppleDouble members beside
/// its items. With the system's default choice they are metadata, not
/// outputs: the archive's one folder still goes directly in, and the review
/// and the report say what happens to each member and which choice applies.
#[test]
fn apple_double_members_are_named_in_the_review_and_the_report() {
    let fixture = macos_tar_fixture();
    let parent = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    assert_eq!(
        workspace.extraction.top_level,
        TopLevel::One {
            name: "Notes".into(),
            folder: true
        }
    );
    assert_eq!(workspace.extraction.placement, Placement::ExistingDirectory);

    workspace.start_extraction(&context);
    let choose = workspace
        .extraction
        .metadata_review
        .as_ref()
        .expect("a metadata review")
        .native_alert(&parent, workspace.appearance, false);
    assert!(
        choose.detail.contains("AppleDouble members"),
        "{}",
        choose.detail
    );
    // The choice that applies, and the command that changes it.
    assert!(
        choose.detail.contains(&format!(
            "macOS metadata in ._ files: {}. Change it with {}",
            crate::preferences::mac_metadata_name(AppleDoubleChoice::default()),
            crate::preferences::mac_metadata_command()
        )),
        "{}",
        choose.detail
    );
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(1), &context);
    finish_job(&mut workspace);
    let alert = workspace
        .extraction
        .metadata_review
        .as_ref()
        .expect("a metadata preview")
        .native_alert(&parent, workspace.appearance, false);
    // The folder chosen for "Directly in" existed, so it keeps its own.
    let expected = if cfg!(target_os = "macos") {
        "AppleDouble members (._ files): 4 applied as macOS metadata · 1 left out (the folder it describes existed before and keeps its own metadata)"
    } else {
        "AppleDouble members (._ files): 5 left out (Leave Out is chosen for macOS metadata)"
    };
    assert!(alert.detail.contains(expected), "{}", alert.detail);
    assert!(
        alert
            .detail
            .contains(&crate::preferences::mac_metadata_command()),
        "{}",
        alert.detail
    );

    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    let finished = report(&workspace);
    assert!(finished.error.is_none(), "{:?}", finished.error);
    assert_eq!(finished.files_written, 3);
    assert_eq!(finished.apple_double.len(), 5);
    let text = frame(&mut workspace);
    assert!(text.contains(expected), "{text}");
    let mut names: Vec<String> = fs::read_dir(parent.join("Notes"))
        .unwrap()
        .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["a.txt", "b.txt", "c.txt"]);
    let top: Vec<_> = fs::read_dir(&parent)
        .unwrap()
        .map(|item| item.unwrap().file_name())
        .collect();
    assert_eq!(top, ["Notes"]);
}

/// With Keep as ._ Files chosen in macOS Metadata in Archives…, the members
/// are files like any other: `._Notes` beside the folder makes two items
/// at the top, so the extraction proposes a new folder, and the review and
/// the report say that they are kept, apart from `._.`, which no file may
/// be named.
#[test]
fn apple_double_members_kept_as_files_are_written() {
    let fixture = macos_tar_fixture();
    let parent = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.apple_double_policy = AppleDoublePolicy::Always(AppleDoubleChoice::Keep);
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    assert_eq!(workspace.extraction.top_level, TopLevel::Several);
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);

    workspace.start_extraction(&context);
    let choose = workspace
        .extraction
        .metadata_review
        .as_ref()
        .expect("a metadata review")
        .native_alert(&parent, workspace.appearance, false);
    assert!(
        choose.detail.contains(&format!(
            "macOS metadata in ._ files: {}. Change it with {}",
            crate::preferences::mac_metadata_name(AppleDoubleChoice::Keep),
            crate::preferences::mac_metadata_command()
        )),
        "{}",
        choose.detail
    );
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    let finished = report(&workspace);
    assert!(finished.error.is_none(), "{:?}", finished.error);
    assert_eq!(finished.files_written, 7);
    let text = frame(&mut workspace);
    assert!(
        text.contains(
            "AppleDouble members (._ files): 4 kept as ._ files · 1 left out (a name that ends in a dot cannot be written)"
        ),
        "{text}"
    );
    let created: Vec<_> = fs::read_dir(&parent)
        .unwrap()
        .map(|item| item.unwrap().path())
        .collect();
    assert_eq!(created.len(), 1, "{created:?}");
    let output = &created[0];
    assert!(output.join("._Notes").is_file());
    let mut names: Vec<String> = fs::read_dir(output.join("Notes"))
        .unwrap()
        .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["._a.txt", "._b.txt", "._c.txt", "a.txt", "b.txt", "c.txt"]
    );
}

#[test]
fn windows_extraction_publishes_the_live_result_before_the_native_report() {
    use egui::accesskit::{Live, Role};
    use std::{cell::Cell, rc::Rc};

    let fixture = archive(&[(b"Note.txt", b"Archive contents")]);
    for (windows, accessible) in [(true, true), (true, false), (false, true)] {
        let context = egui::Context::default();
        if accessible {
            context.enable_accesskit();
        }
        let mut workspace = open(&fixture);
        workspace.windows_workspace = windows;
        workspace.extraction.destination = fixture.directory.clone();
        let presented = Rc::new(Cell::new(0));
        let count = presented.clone();
        workspace.set_native_alerts(Box::new(move |alert, _| {
            assert_eq!(alert.question, "Extraction complete");
            count.set(count.get() + 1);
            Box::pin(std::future::pending())
        }));
        let render = |workspace: &mut ArchiveWorkspace, time| {
            let input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                workspace.show(ui);
                workspace.service_native_picker(&NoNativeParent, ui.ctx());
            });
            output.textures_delta.clear();
            output.platform_output.accesskit_update.and_then(|tree| {
                tree.nodes.into_iter().find_map(|(id, node)| {
                    (node.role() == Role::Status && node.label() == Some(workspace.status.as_str()))
                        .then_some((id, node.live()))
                })
            })
        };
        workspace.status = "Extracting files".into();
        let progress = render(&mut workspace, 0.0);
        let ticket = Ticket {
            generation: workspace.generation,
            request: 1,
        };
        let report = extraction_report(ExtractionStatus::Completed);
        workspace.apply_extraction_result(ticket, Ok(Completed::Extraction(Box::new(report))));
        let result = render(&mut workspace, 1.0);
        if windows && accessible {
            let (id, priority) = result.unwrap();
            assert_ne!(
                progress.unwrap().0,
                id,
                "progress must not repeat the result"
            );
            assert_eq!(priority, None, "allow the Inspector focus change to finish");
            assert_eq!(
                presented.get(),
                0,
                "the native dialog took focus before the live update"
            );
            assert_eq!(render(&mut workspace, 1.05), result);
            assert_eq!(presented.get(), 0);
            // The first repaint after focus returned can be late. Start
            // the dialog delay when the status actually becomes live.
            let live = Some((id, Some(Live::Polite)));
            assert_eq!(render(&mut workspace, 1.4), live);
            assert_eq!(render(&mut workspace, 1.6), live);
            assert_eq!(presented.get(), 0);
            assert_eq!(render(&mut workspace, 1.8), live);
        }
        assert_eq!(presented.get(), 1);
        render(&mut workspace, 2.0);
        assert_eq!(presented.get(), 1);
    }
}

#[test]
fn stopping_before_output_reports_the_destination_without_a_recovery_question() {
    let fixture = archive(&[(b"Note.txt", b"Archive contents")]);
    for (placement, notice) in [
        (
            Placement::ExistingDirectory,
            "Nothing was written to the folder.",
        ),
        (
            Placement::NewDirectory,
            "No destination directory was created by this operation.",
        ),
    ] {
        let context = egui::Context::default();
        let mut workspace = open(&fixture);
        workspace.windows_workspace = true;
        workspace.extraction = ExtractionDialog {
            open: true,
            destination: fixture.directory.join("Output"),
            placement,
            state: ExtractionState::Finished(Err(ArchiveError::Cancelled)),
            ..Default::default()
        };
        let target = native_path::display(&workspace.extraction.target());
        let alerts = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let shown = alerts.clone();
        workspace.set_native_alerts(Box::new(move |alert, _| {
            shown.borrow_mut().push(alert);
            Box::pin(std::future::pending())
        }));
        workspace.service_native_picker(&NoNativeParent, &context);
        let alerts = alerts.borrow();
        assert_eq!(alerts.len(), 1);
        let alert = &alerts[0];
        assert_eq!(alert.question, "Extraction canceled");
        assert_eq!(alert.detail, format!("{target}\n\n{notice}"));
        assert_eq!(alert.kind, crate::AlertKind::Information);
        assert!(alert.actions.is_empty());
        assert_eq!(alert.default_label(), "Done");
    }
}

#[test]
fn completed_extraction_opens_an_owned_native_report_with_its_destination() {
    let fixture = archive(&[(b"Note.txt", b"Archive contents")]);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    let target = folder(&fixture);
    workspace.extraction = ExtractionDialog {
        open: true,
        destination: target.clone(),
        placement: Placement::NewDirectory,
        state: ExtractionState::Finished(Ok(Box::new(extraction_report(
            ExtractionStatus::Completed,
        )))),
        ..Default::default()
    };

    let alerts = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = alerts.clone();
    let completion = std::rc::Rc::new(std::cell::RefCell::new(None));
    let answer = completion.clone();
    workspace.set_native_alerts(Box::new(move |alert, _| {
        recorded.borrow_mut().push(alert);
        answer_from_callback(|callback| {
            *answer.borrow_mut() = Some(callback);
            Ok(())
        })
    }));

    workspace.service_native_picker(&NoNativeParent, &context);

    let alerts = alerts.borrow();
    assert_eq!(alerts.len(), 1);
    let alert = &alerts[0];
    assert_eq!(alert.question, "Extraction complete");
    assert_eq!(alert.kind, crate::AlertKind::Information);
    assert!(alert.detail.contains(&native_path::display(&target)));
    assert!(alert.detail.contains("The source archive is unchanged."));
    assert!(
        alert.actions[0]
            .label
            .eq_ignore_ascii_case("Copy destination")
    );
    assert_eq!(alert.default_label(), "Done");
    assert!(!workspace.workspace_idle());
}

/// An extraction that left out what cannot be read is not called complete
/// (#1035).
#[test]
fn the_report_says_how_many_files_could_not_be_read() {
    use arcforge_core::archive::{SkipReason, SkippedOutput};
    let mut report = extraction_report(ExtractionStatus::Completed);
    assert_eq!(
        crate::extraction_report::heading(&report),
        "Extraction complete"
    );
    let skipped = |entry, reason| SkippedOutput {
        entry_id: Some(entry),
        path: format!("{entry}.bin"),
        reason,
    };
    report.skipped = vec![skipped(1, SkipReason::Chosen)];
    assert_eq!(
        crate::extraction_report::heading(&report),
        "Extraction complete"
    );

    report.skipped.push(skipped(2, SkipReason::NotRead));
    assert_eq!(
        crate::extraction_report::heading(&report),
        "Some files were not extracted"
    );
    let lines = crate::extraction_report::counts_lines(&report);
    assert!(
        lines.contains(&"1 file could not be read and was left out".to_owned()),
        "{lines:?}"
    );
    assert!(lines.contains(&"1 skipped".to_owned()), "{lines:?}");
    assert_eq!(
        crate::extraction_job::report_status(&report),
        "Extracted 1 file · 16 B · 1 file could not be read"
    );
}

/// Everything in the list of a damaged archive was extracted, and the list
/// can lack files (#1066).
#[test]
fn the_report_of_a_damaged_archive_says_that_files_may_be_missing() {
    let mut report = extraction_report(ExtractionStatus::Completed);
    let damage = "The archive is damaged at byte 512: the file ends here.";
    report.archive_damage = Some(damage.into());
    report.warnings = vec![damage.into()];
    assert_eq!(
        crate::extraction_report::heading(&report),
        "Some files may be missing"
    );
    assert_eq!(
        crate::extraction_job::report_status(&report),
        "Extracted 1 file · 16 B · The archive is damaged, so files may be missing"
    );

    // The checksum of the whole is wrong, and every file is there.
    let mut doubtful = report.clone();
    doubtful.contents_in_doubt = true;
    assert_eq!(
        crate::extraction_report::heading(&doubtful),
        "Some files may be damaged"
    );
    assert_eq!(
        crate::extraction_job::report_status(&doubtful),
        "Extracted 1 file · 16 B · The archive is damaged, so files may be wrong"
    );

    let fixture = archive(&[(b"Note.txt", b"Archive contents")]);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.extraction.destination = folder(&fixture);
    let alerts = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let shown = alerts.clone();
    workspace.set_native_alerts(Box::new(move |alert, _| {
        shown.borrow_mut().push(alert);
        crate::answer_from_callback(|_| Ok(()))
    }));
    workspace.extraction.open = true;
    workspace.extraction.state = ExtractionState::Finished(Ok(Box::new(report)));
    workspace.service_native_picker(&NoNativeParent, &context);
    let alerts = alerts.borrow();
    let [alert] = alerts.as_slice() else {
        panic!("{} alerts", alerts.len());
    };
    assert_eq!(alert.question, "Some files may be missing");
    assert_eq!(alert.kind, crate::AlertKind::Warning);
    assert_eq!(alert.detail.matches(damage).count(), 1, "{}", alert.detail);
}

/// A solid RAR in `fixture` whose `._` member comes after a large file,
/// and an existing folder `out` beside it that holds an older copy of that
/// file. Returns the large file's data.
fn solid_rar_with_member(fixture: &mut Fixture) -> (Vec<u8>, PathBuf) {
    solid_rar_with(fixture, b"just a file")
}

/// The same with `member` in the `._` file.
fn solid_rar_with(fixture: &mut Fixture, member: &[u8]) -> (Vec<u8>, PathBuf) {
    use arcforge_core::archive::rar::RarWriteOptions;
    use arcforge_core::archive::{
        CreateFormat, CreateOptions, InputLimits, StreamLimits, create_archive_encrypted,
        plan_new_archive_inputs,
    };
    let big: Vec<u8> = (0..2 * 1024 * 1024)
        .map(|at| b"solid stream text\n"[at % 18])
        .collect();
    let items = fixture.directory.join("items");
    fs::create_dir_all(items.join("Notes")).unwrap();
    fs::create_dir_all(items.join("__MACOSX/Notes")).unwrap();
    fs::write(items.join("Notes/a.txt"), &big).unwrap();
    fs::write(items.join("__MACOSX/Notes/._a.txt"), member).unwrap();
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(
        &[items.join("Notes"), items.join("__MACOSX")],
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    fixture.path = fixture.directory.join("solid.rar");
    create_archive_encrypted(
        &inputs,
        &fixture.path,
        &CreateOptions {
            format: CreateFormat::Rar(RarWriteOptions {
                solid: true,
                ..RarWriteOptions::default()
            }),
            ..CreateOptions::default()
        },
        None,
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let out = folder(fixture);
    fs::create_dir(out.join("Notes")).unwrap();
    fs::write(out.join("Notes/a.txt"), b"old").unwrap();
    (big, out)
}

/// Leave out macOS metadata and extract everything into `out` itself, so
/// the member is read first and the large file is in the way.
fn review_into(workspace: &mut ArchiveWorkspace, out: &Path, context: &egui::Context) {
    workspace.apple_double_policy = AppleDoublePolicy::Always(AppleDoubleChoice::Skip);
    workspace.review_extraction_parent(ExtractionScope::All, out.to_path_buf(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction.placement_chosen = true;
    start_default_extraction(workspace, context);
    until_held(workspace);
}

/// The questions of the native alerts that show the finished extraction's
/// report. The alerts stay open, and the window must not draw its own.
fn native_report(workspace: &mut ArchiveWorkspace, context: &egui::Context) -> Vec<String> {
    let questions = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = questions.clone();
    let open = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    workspace.set_native_alerts(Box::new(move |alert, _| {
        recorded.borrow_mut().push(alert.question);
        let open = open.clone();
        answer_from_callback(move |callback| {
            open.borrow_mut().push(callback);
            Ok(())
        })
    }));
    workspace.service_native_picker(&NoNativeParent, context);
    // The window's own report has these buttons; the status line may
    // name the result.
    let text = frame(workspace);
    assert!(!text.contains("Copy destination"), "{text}");
    assert!(!text.contains("Return to archive"), "{text}");
    questions.take()
}

/// Run the job until it ends or waits on a review.
fn until_held(workspace: &mut ArchiveWorkspace) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while workspace.extraction.held.is_none()
        && (workspace.current.is_some() || workspace.operations.busy())
    {
        workspace.poll();
        assert!(std::time::Instant::now() < deadline, "{}", workspace.status);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn a_solid_archive_goes_on_from_the_conflict_list_in_the_same_job() {
    let mut fixture = Fixture::new(b"unused.txt");
    let (big, out) = solid_rar_with_member(&mut fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    review_into(&mut workspace, &out, &context);
    // The job holds what it decoded while the list waits for choices.
    let job = workspace.extraction.job.expect("the job waits on the list");
    assert!(workspace.extraction.held.is_some());
    assert!(!workspace.workspace_idle());
    assert!(workspace.can_run_extraction());
    let list = conflicts(&mut workspace);
    assert_eq!(list.rows.len(), 1);
    assert_eq!(list.item(0).path, "Notes/a.txt");
    let root_names = names(&out);
    match root_names.as_slice() {
        [notes] => assert_eq!(notes, "Notes"),
        #[cfg(windows)]
        [stage, notes] if stage.starts_with(".arcforge-spool-") => {
            use std::os::windows::fs::MetadataExt as _;

            // Windows stages on the destination volume while the review is open.
            const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
            let metadata = fs::symlink_metadata(out.join(stage)).unwrap();
            assert!(metadata.is_dir());
            assert_ne!(metadata.file_attributes() & FILE_ATTRIBUTE_HIDDEN, 0);
            assert_eq!(notes, "Notes");
        }
        _ => panic!("unexpected entries while reviewing conflicts: {root_names:?}"),
    }
    assert_eq!(names(&out.join("Notes")), ["a.txt"]);
    let text = frame(&mut workspace);
    assert!(text.contains("Nothing has been written yet"), "{text}");

    conflicts(&mut workspace).apply_to_all(ConflictChoice::KeepBoth);
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    assert_eq!(
        workspace.extraction.job,
        Some(job),
        "no second job decodes again"
    );
    finish_job(&mut workspace);
    let report = report(&workspace);
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.kept_both.len(), 1);
    assert!(workspace.extraction.held.is_none());
    assert!(workspace.workspace_idle());
    assert_eq!(names(&out), ["Notes", "__MACOSX"]);
    assert_eq!(fs::read(out.join("Notes/a.txt")).unwrap(), b"old");
    let kept = keep_both_name("a", ".txt");
    assert_eq!(fs::read(out.join("Notes").join(kept)).unwrap(), big);
    assert_eq!(
        fs::read(out.join("__MACOSX/Notes/._a.txt")).unwrap(),
        b"just a file"
    );
    // The held job's result is reported as any extraction's, natively.
    assert_eq!(
        native_report(&mut workspace, &context),
        ["Extraction complete"]
    );
    assert!(!workspace.workspace_idle());
}

#[test]
fn closing_a_held_conflict_list_ends_its_job_with_nothing_written() {
    for step in [ConflictStep::Back, ConflictStep::Dismiss] {
        let mut fixture = Fixture::new(b"unused.txt");
        let (_, out) = solid_rar_with_member(&mut fixture);
        let context = egui::Context::default();
        let mut workspace = open(&fixture);
        review_into(&mut workspace, &out, &context);
        assert!(workspace.extraction.held.is_some(), "{step:?}");
        workspace.apply_conflict_step(step, &context);
        // Nothing else starts until the job has ended and removed its stage.
        assert!(!workspace.workspace_idle(), "{step:?}");
        assert!(!workspace.can_run_extraction(), "{step:?}");
        finish_job(&mut workspace);
        assert!(workspace.extraction.held.is_none(), "{step:?}");
        assert!(workspace.workspace_idle(), "{step:?}");
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        assert_eq!(names(&out), ["Notes"]);
        assert_eq!(names(&out.join("Notes")), ["a.txt"]);
        // A closed review has no report to show.
        assert_eq!(
            native_report(&mut workspace, &context),
            Vec::<String>::new()
        );
        workspace.native_alerts = None;

        // The next extraction is a job of its own. The member read for the
        // closed list is known now, so nothing is held for this one.
        if step == ConflictStep::Back {
            extract(&mut workspace, &context);
            assert!(workspace.extraction.held.is_none());
            conflicts(&mut workspace).apply_to_all(ConflictChoice::Skip);
            workspace.apply_conflict_step(ConflictStep::Extract, &context);
            finish_job(&mut workspace);
            assert_eq!(report(&workspace).skipped.len(), 1);
            assert_eq!(fs::read(out.join("Notes/a.txt")).unwrap(), b"old");
        }
    }
}

/// Quitting while a job holds its decoder for the conflict list ends the job
/// as Cancel at the list does. The window stays open until the job has
/// ended and removed its stage, as for a running extraction, and then
/// closes.
#[test]
fn quitting_at_a_held_conflict_list_waits_for_the_job_to_end() {
    let mut fixture = Fixture::new(b"unused.txt");
    let (_, out) = solid_rar_with_member(&mut fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    review_into(&mut workspace, &out, &context);
    assert!(workspace.extraction.held.is_some());
    assert!(
        workspace.hold_window_close(),
        "the job still holds its stage"
    );
    assert!(!workspace.operations.is_idle());
    assert!(workspace.hold_window_close(), "the job is still ending");
    finish_job(&mut workspace);
    assert!(workspace.extraction.held.is_none());
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!workspace.hold_window_close(), "the window closes now");
    // Nothing was written. On Windows the stage was a hidden folder here.
    assert_eq!(names(&out), ["Notes"]);
    assert_eq!(names(&out.join("Notes")), ["a.txt"]);
}

#[test]
fn the_metadata_review_after_the_conflict_list_is_answered_by_the_same_job() {
    let mut fixture = Fixture::new(b"unused.txt");
    let (big, out) = solid_rar_with_member(&mut fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.apple_double_policy = AppleDoublePolicy::Always(AppleDoubleChoice::Skip);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction.placement_chosen = true;
    workspace.start_extraction(&context);
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(1), &context);
    until_held(&mut workspace);
    let job = workspace.extraction.job.expect("the job waits on the list");
    conflicts(&mut workspace).set(0, ConflictChoice::KeepBoth);
    workspace.extract_with_choices(&context);
    until_held(&mut workspace);
    assert_eq!(workspace.extraction.job, Some(job));

    let copied_name = keep_both_name("a", ".txt");
    let alert = workspace
        .extraction
        .metadata_review
        .as_ref()
        .expect("the metadata review")
        .native_alert(&out, workspace.appearance, false);
    assert!(alert.detail.contains(&copied_name), "{}", alert.detail);
    let copied = out.join("Notes").join(copied_name);
    assert!(!copied.exists());
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    assert_eq!(
        workspace.extraction.job,
        Some(job),
        "no second job decodes again"
    );
    finish_job(&mut workspace);
    assert_eq!(report(&workspace).status, ExtractionStatus::Completed);
    assert_eq!(fs::read(copied).unwrap(), big);
    assert_eq!(fs::read(out.join("Notes/a.txt")).unwrap(), b"old");
    assert_eq!(
        native_report(&mut workspace, &context),
        ["Extraction complete"]
    );
}

/// An extraction that stopped for memory before it wrote anything asks in
/// the memory alert alone: no extraction report is drawn or presented
/// beside it, and Cancel closes the sheet without one (#579).
#[test]
fn an_extraction_stopped_for_memory_shows_no_report_beside_the_memory_alert() {
    use arcforge_core::archive::MemoryLimit;
    const GIB: u64 = 1024 * 1024 * 1024;
    let fixture = archive(&[(b"Note.txt", b"Archive contents")]);
    let parent = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    // Extractions run as queued operations (#46).
    let tasks = hold_jobs(&mut workspace);
    let alerts = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = alerts.clone();
    workspace.set_native_alerts(Box::new(move |alert, _| {
        recorded.borrow_mut().push(alert);
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    start_default_extraction(&mut workspace, &context);
    let task = tasks.try_recv().unwrap();
    assert!(matches!(task.task, Task::Extract { .. }));
    tasks.send(Reply {
        ticket: task.ticket,
        result: Err(ArchiveError::MemoryNeeded {
            needed: 2 * GIB,
            limit: MemoryLimit::Available { bytes: GIB },
        }),
    });
    workspace.poll();
    assert!(workspace.memory_prompt_on_screen());
    let text = frame(&mut workspace);
    assert!(!text.contains("Could not extract"), "{text}");

    workspace.service_native_picker(&NoNativeParent, &context);
    workspace.service_native_picker(&NoNativeParent, &context);
    let questions: Vec<String> = alerts
        .borrow()
        .iter()
        .map(|alert| alert.question.clone())
        .collect();
    assert_eq!(questions, ["Allow ArcForge to use 2 GiB of memory?"]);
    assert!(!workspace.extraction.open);
    assert_eq!(
        workspace.status,
        "Nothing was written: decoding needs 2 GiB of memory."
    );
    assert_eq!(fs::read_dir(&parent).unwrap().count(), 0);
}

/// An extraction that stopped for memory after it wrote part of its output
/// does not ask: the extraction report says it failed, keeps what was
/// written and names the amount (#579).
#[test]
fn an_extraction_that_wrote_before_stopping_for_memory_reports_the_amount() {
    use arcforge_core::archive::MemoryLimit;
    const GIB: u64 = 1024 * 1024 * 1024;
    let fixture = archive(&[(b"Note.txt", b"Archive contents")]);
    let parent = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    // Extractions run as queued operations (#46).
    let tasks = hold_jobs(&mut workspace);
    let alerts = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = alerts.clone();
    workspace.set_native_alerts(Box::new(move |alert, _| {
        recorded.borrow_mut().push(alert);
        Box::pin(std::future::pending())
    }));
    workspace.review_extraction_parent(ExtractionScope::All, parent, false);
    start_default_extraction(&mut workspace, &context);
    let task = tasks.try_recv().unwrap();
    let mut partial = super::extraction_report(ExtractionStatus::Failed);
    partial.completed_entries.clear();
    partial.error = Some(ArchiveError::MemoryNeeded {
        needed: 2 * GIB,
        limit: MemoryLimit::Available { bytes: GIB },
    });
    tasks.send(Reply {
        ticket: task.ticket,
        result: Ok(Completed::Extraction(Box::new(partial))),
    });
    workspace.poll();
    assert!(!workspace.memory_prompt_on_screen());

    workspace.service_native_picker(&NoNativeParent, &context);
    let alerts = alerts.borrow();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].question, "Extraction failed");
    assert!(
        alerts[0]
            .detail
            .contains("decoding needs 2 GiB of memory, and 1 GiB is available now"),
        "{}",
        alerts[0].detail
    );
    assert!(
        alerts[0].detail.contains("The new directory is retained."),
        "{}",
        alerts[0].detail
    );
}

#[test]
fn writing_extraction_offers_background_in_the_progress_sheet() {
    let fixture = archive(&[(b"one.txt", b"one")]);
    let target = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    let tasks = hold_jobs(&mut workspace);
    workspace.review_extraction_parent(ExtractionScope::All, target, false);
    assert!(!frame(&mut workspace).contains("Continue in background"));

    start_default_extraction(&mut workspace, &context);
    let pending = tasks
        .try_recv()
        .expect("the write is waiting on the worker");
    assert!(matches!(pending.task, Task::Extract { .. }));
    assert!(frame(&mut workspace).contains("Continue in background"));
}

#[test]
fn the_window_holds_input_while_native_extraction_progress_is_attached() {
    let fixture = archive(&[(b"one.txt", b"one")]);
    let target = folder(&fixture);
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, target, false);
    workspace.begin_extraction_progress(false);
    let events = vec![
        egui::Event::Text("x".into()),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 10.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::PointerButton {
            pos: egui::pos2(100.0, 50.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    let mut input = egui::RawInput {
        events: events.clone(),
        ..Default::default()
    };

    workspace.set_native_extraction_progress_attached(true);
    assert!(workspace.extraction_progress_request().is_some());
    workspace.hold_input_under_a_dialog(&mut input);
    assert!(input.events.is_empty());

    workspace.set_native_extraction_progress_attached(false);
    input.events = events.clone();
    workspace.hold_input_under_a_dialog(&mut input);
    assert_eq!(input.events, events);
}

#[test]
fn native_extraction_progress_cancels_only_its_current_stage() {
    let fixture = archive(&[(b"one.txt", b"one")]);
    let target = folder(&fixture);
    let source = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, target.clone(), false);
    workspace.set_native_extraction_progress_attached(true);

    workspace.begin_extraction_progress(true);
    let checking = workspace.native_extraction_progress().unwrap();
    assert_eq!(checking.heading, "Checking the destination…");
    assert_eq!(checking.fraction, None);
    assert!(checking.can_cancel);
    assert!(!checking.can_background);
    let ExtractionState::Running { progress, .. } = &mut workspace.extraction.state else {
        panic!("checking stage has no progress state");
    };
    *progress = Some(arcforge_core::archive::ExtractionProgress {
        phase: ExtractionPhase::Checking,
        completed_entries: 0,
        total_entries: 0,
        bytes_written: 0,
        total_bytes: 0,
        current_entry: None,
    });
    let estimating = workspace.native_extraction_progress().unwrap();
    assert_eq!(estimating.fraction, None);
    assert_eq!(estimating.counts, None);

    #[cfg(target_os = "macos")]
    {
        workspace.show_extraction_progress(arcforge_core::archive::ExtractionProgress {
            phase: ExtractionPhase::Checking,
            completed_entries: 28_512,
            total_entries: 0,
            bytes_written: 0,
            total_bytes: 0,
            current_entry: None,
        });
        let measured = workspace.native_extraction_progress().unwrap();
        assert_eq!(measured.fraction, None);
        assert_eq!(measured.counts.as_deref(), Some("28,512 entries checked"));
        assert!(measured.can_cancel && measured.item.is_none());
    }

    // A held worker can resume on the same ticket. The second stage must
    // still reject a click made against the first stage's progress window.
    workspace.begin_extraction_progress(false);
    let writing = workspace.native_extraction_progress().unwrap();
    assert_ne!(writing.serial, checking.serial);
    workspace.cancel_native_extraction_progress(checking.serial, &context);
    assert!(workspace.native_extraction_progress().unwrap().can_cancel);

    let ExtractionState::Running { progress, .. } = &mut workspace.extraction.state else {
        panic!("writing stage has no progress view");
    };
    *progress = Some(arcforge_core::archive::ExtractionProgress {
        phase: ExtractionPhase::Extracting,
        completed_entries: 5,
        total_entries: 10,
        bytes_written: u64::MAX / 2 + 1,
        total_bytes: u64::MAX,
        current_entry: None,
    });
    let view = workspace.native_extraction_progress().unwrap();
    assert_eq!(view.fraction, Some(500));
    assert!(view.counts.unwrap().starts_with("5 of 10 entries"));

    #[cfg(target_os = "macos")]
    {
        let ExtractionState::Running {
            progress: Some(sample),
            ..
        } = &mut workspace.extraction.state
        else {
            panic!("writing stage has no sample");
        };
        sample.bytes_written = 13;
        sample.total_bytes = 0;
        let unknown = workspace.native_extraction_progress().unwrap();
        assert_eq!(unknown.fraction, None);
        assert!(unknown.counts.unwrap().starts_with("5 of 10 entries"));
    }

    workspace.cancel_native_extraction_progress(writing.serial, &context);
    let stopping = workspace.native_extraction_progress().unwrap();
    assert_eq!(stopping.heading, "Canceling extraction…");
    assert!(!stopping.can_cancel);
    assert!(!stopping.can_background);
    assert!(stopping.notice.contains("retained"));
    assert!(fs::read_dir(target).unwrap().next().is_none());
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
}

#[cfg(feature = "native-capture")]
#[test]
fn captured_destination_check_waits_for_the_workspaces_cancel() {
    use crate::native_capture::{ReadyScene, Scene};

    let fixture = archive(&[(b"Documents/README.txt", b"new readme")]);
    let destination = crate::native_capture::extraction_capture_folder(&fixture.path).unwrap();
    let source = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.selected_folders.insert("Documents/".into());
    workspace.set_native_extraction_progress_attached(true);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let running = loop {
        workspace.poll();
        if let Some(ReadyScene::ExtractionProgress(progress)) = workspace
            .prepare_progress_capture(Scene::ExtractProgress, &context)
            .unwrap()
        {
            break progress;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    assert!(!running.canceled);
    // The check is a queued operation beside the worker (#46).
    assert!(workspace.extraction.job.is_some());
    assert!(workspace.current.is_none());
    workspace.cancel_native_extraction_progress(running.serial, &context);
    finish_job(&mut workspace);
    let Some(ReadyScene::ExtractionProgress(canceled)) = workspace
        .prepare_progress_capture(Scene::ExtractProgressCanceled, &context)
        .unwrap()
    else {
        panic!("the worker did not report cancellation");
    };
    assert!(canceled.canceled);
    assert_eq!(canceled.serial, running.serial);
    assert_eq!(canceled.snapshot_id, running.snapshot_id);
    assert!(!workspace.extraction.open);
    assert_eq!(fs::read(&fixture.path).unwrap(), source);

    fs::remove_dir_all(&destination).unwrap();
    assert!(
        workspace
            .prepare_progress_capture(Scene::ExtractProgressCanceled, &context)
            .is_err()
    );
    assert!(!destination.exists());
}

/// The vertical centers of the labels in `rows`, next to the center of the
/// text in the control of the same row.
fn row_centers(workspace: &mut ArchiveWorkspace, rows: &[(&str, &str)]) -> Vec<(String, f32, f32)> {
    let context = egui::Context::default();
    configure_style(&context);
    let mut output = None;
    for pass in 0..3 {
        let mut frame = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100.0, 800.0),
                )),
                time: Some(f64::from(pass) * 0.1),
                ..Default::default()
            },
            |ui| workspace.show(ui),
        );
        frame.textures_delta.clear();
        output = Some(frame);
    }
    let mut output = output.unwrap();
    // Look in the sheet first, which is painted last: the Windows and Linux
    // menu bar has a File of its own.
    output.shapes.reverse();
    let center = |text: &str| {
        painted_text_rect(&output, text)
            .unwrap_or_else(|| panic!("{text} is not drawn"))
            .0
            .center()
            .y
    };
    rows.iter()
        .map(|(label, control)| ((*label).to_owned(), center(label), center(control)))
        .collect()
}

#[test]
fn drawn_extraction_labels_share_the_center_line_of_their_controls() {
    let fixture = archive(&[(b"Project/a.txt", b"new"), (b"Project/b.txt", b"b")]);
    let out = folder(&fixture);
    fs::create_dir(out.join("Project")).unwrap();
    fs::write(out.join("Project/a.txt"), b"old").unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, out, false);
    workspace.extraction.expanded = true;
    let mut centers = row_centers(
        &mut workspace,
        &[
            ("Where", "Choose…"),
            ("If a file exists", "Ask"),
            ("If a folder exists", "Merge"),
        ],
    );
    extract(&mut workspace, &context);
    centers.extend(row_centers(
        &mut workspace,
        &[
            ("Apply to all:", "Replace"),
            ("Project/a.txt", "Choose…"),
            ("File exists", "Choose…"),
        ],
    ));
    for (label, text, control) in centers {
        assert!(
            (text - control).abs() <= 1.0,
            "{label}: label center {text}, control center {control}"
        );
    }
}

/// With the limits open, the options are higher than the smallest window
/// (#786). The buttons stay, and Tab scrolls to every control.
#[test]
fn the_drawn_form_keeps_its_buttons_and_the_focused_control_in_the_smallest_window() {
    let fixture = archive(&[(b"a.txt", b"a"), (b"b.txt", b"b")]);
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = open(&fixture);
    let size = egui::vec2(900.0, 440.0);
    let mut frame_index = 0;
    // A key, and the frames a scroll animation takes.
    let mut press = |workspace: &mut ArchiveWorkspace, key: Option<egui::Key>| {
        let mut update = None;
        for step in 0..30 {
            frame_index += 1;
            let events = key.filter(|_| step == 0).map_or_else(Vec::new, |key| {
                [true, false]
                    .map(|pressed| egui::Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .to_vec()
            });
            let modifiers = egui::Modifiers::NONE;
            let output = native_workspace_frame_with(
                &context,
                workspace,
                size,
                frame_index,
                events,
                modifiers,
            );
            update = output.platform_output.accesskit_update;
        }
        update.expect("enabled accessibility tree")
    };
    press(&mut workspace, None);
    choose_extraction_parent(&mut workspace, ExtractionScope::All);
    workspace.extraction.expanded = true;
    press(&mut workspace, None);
    let mut seen = Vec::new();
    for _ in 0..24 {
        let update = press(&mut workspace, Some(egui::Key::Tab));
        let label = |node: &egui::accesskit::Node| node.label().unwrap_or_default().to_owned();
        let focused = update.nodes.iter().find(|(id, _)| *id == update.focus);
        let name = focused.map(|(_, node)| label(node)).unwrap_or_default();
        let id = context.memory(|memory| memory.focused()).unwrap();
        let control = context.read_response(id).unwrap();
        // The scrolling stops at a whole pixel, a part of a point away.
        assert!(
            control
                .interact_rect
                .expand(1.0)
                .contains_rect(control.rect),
            "{name} is cut off: {:?} of {:?}",
            control.interact_rect,
            control.rect
        );
        if name == "Extraction limits" && !seen.contains(&name) {
            press(&mut workspace, Some(egui::Key::Space));
        }
        for button in ["Continue…", "Cancel"] {
            let (_, node) = update
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some(button))
                .unwrap();
            let bounds = node.bounds().unwrap();
            assert!(bounds.y1 < f64::from(size.y), "{button}: {bounds:?}");
        }
        seen.push(name);
    }
    for control in ["Choose…", "Extraction limits", "Continue…", "Cancel"] {
        assert!(
            seen.iter().any(|name| name == control),
            "{control}: {seen:?}"
        );
    }
}

/// Work the user starts has no limit on its paths, so no number stands for it.
#[test]
fn the_forms_name_only_limits_that_exist() {
    let fixture = archive(&[(b"a.txt", b"a")]);
    let mut workspace = open(&fixture);
    workspace.set_native_extraction_form_attached(true);
    choose_extraction_parent(&mut workspace, ExtractionScope::All);
    let limits = workspace.native_extraction_form().unwrap().limits;
    assert!(limits.contains("No limit"), "{limits}");
    assert!(!limits.contains(&usize::MAX.to_string()), "{limits}");
}

/// Scene 127 captures a writing extraction. Scene 120 observes the same job
/// in the background beside an archive test. The next scene stops both jobs.
#[cfg(feature = "native-capture")]
#[test]
fn captured_operations_run_together_and_stop_before_the_next_scene() {
    use crate::native_capture::{ReadyScene, Scene};

    let fixture = archive(&[
        (b"Documents/README.txt", b"new readme"),
        (b"Documents/Second.txt", b"second entry"),
    ]);
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.set_native_extraction_progress_attached(true);
    let output = fixture.path.parent().unwrap().join("operations");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let progress = loop {
        workspace.poll();
        if let Some(ReadyScene::ExtractionProgress(progress)) = workspace
            .prepare_operations_capture(Scene::ExtractWritingProgress, &context)
            .unwrap()
        {
            break progress;
        }
        assert!(std::time::Instant::now() < deadline, "{}", workspace.status);
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    assert!(progress.bytes_written > 0);
    // The worker can reach the gate after a poll that consumed only its
    // initial zero-byte sample. The scene must wait for the writing sample.
    let ExtractionState::Running {
        progress: Some(sample),
        ..
    } = &mut workspace.extraction.state
    else {
        panic!("writing stage has no progress sample");
    };
    let written = std::mem::take(&mut sample.bytes_written);
    assert!(
        workspace
            .prepare_operations_capture(Scene::ExtractWritingProgress, &context)
            .unwrap()
            .is_none()
    );
    let ExtractionState::Running {
        progress: Some(sample),
        ..
    } = &mut workspace.extraction.state
    else {
        panic!("waiting for the writing sample changed the extraction stage");
    };
    sample.bytes_written = written;
    let written_bytes: u64 = walk(&output)
        .iter()
        .filter_map(|path| path.metadata().ok().filter(|metadata| metadata.is_file()))
        .map(|metadata| metadata.len())
        .sum();
    assert_eq!(written_bytes, progress.bytes_written);
    assert!(
        workspace
            .native_extraction_progress()
            .unwrap()
            .can_background
    );
    workspace.background_native_extraction_progress(progress.serial, &context);
    assert!(workspace.native_extraction_progress().is_none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let ready = loop {
        workspace.poll();
        if let Some(ReadyScene::Operations(ready)) = workspace
            .prepare_operations_capture(Scene::Operations, &context)
            .unwrap()
        {
            break ready;
        }
        assert!(std::time::Instant::now() < deadline, "{}", workspace.status);
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    let name = fixture.path.file_name().unwrap().to_string_lossy();
    assert_eq!(Some(ready.extraction_job), progress.extraction_job);
    assert_eq!(ready.snapshot_id, progress.snapshot_id);
    assert_eq!(ready.button, "2 Operations…");
    assert!(
        ready.lines[0].starts_with(&format!("Extract “{name}” · Extracting ")),
        "{:?}",
        ready.lines
    );
    assert_eq!(ready.lines[1], format!("Test “{name}” · Running…"));
    assert_eq!(ready.status, format!("Testing “{name}”…"));
    assert!(ready.worker_idle);
    assert!(ready.archive_can_open);
    let text = frame(&mut workspace);
    assert!(text.contains("2 Operations…"), "{text}");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !workspace.capture_operations_stopped(Scene::StagedCopies) {
        workspace.poll();
        assert!(std::time::Instant::now() < deadline, "{}", workspace.status);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(workspace.operations.is_idle());
    assert!(
        workspace.error.is_none(),
        "stopping a background extraction should leave the archive window usable: {:?}",
        workspace.error
    );
    assert!(workspace.activity.entries().iter().any(|(_, entry)| {
        entry.kind == arcforge_core::activity::ActivityKind::Extract
            && entry.outcome == arcforge_core::activity::ActivityOutcome::Canceled
    }));
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[cfg(feature = "native-capture")]
fn walk(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(walk(&path));
        }
        found.push(path);
    }
    found
}

#[test]
fn stop_in_activity_at_a_held_list_ends_the_review_and_the_window_closes() {
    let mut fixture = Fixture::new(b"unused.txt");
    let (_, out) = solid_rar_with_member(&mut fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    review_into(&mut workspace, &out, &context);
    let (id, _) = workspace.extraction.job.expect("the review holds its job");
    assert_eq!(
        workspace.operations.state(id),
        Some(arcforge_core::jobs::JobState::WaitingForInput)
    );
    let before = names(&out.join("Notes"));
    // What Stop in Activity and in the status bar does.
    workspace.stop_operation(id);
    assert!(
        !matches!(workspace.extraction.state, ExtractionState::Conflicts(_)),
        "the list closed"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while workspace.extraction.held.is_some() || !workspace.operations.is_idle() {
        workspace.poll();
        assert!(
            std::time::Instant::now() < deadline,
            "the held job never ended"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!workspace.hold_window_close(), "the window can close");
    assert!(!matches!(
        workspace.extraction.state,
        ExtractionState::Running { .. }
    ));
    assert_eq!(names(&out.join("Notes")), before, "nothing was written");
}

#[test]
fn short_extraction_goes_to_the_destination_check_without_a_metadata_question() {
    let fixture = archive(&[(b"one.txt", b"from the archive")]);
    let out = folder(&fixture);
    fs::write(out.join("one.txt"), b"keep me").unwrap();
    let mut workspace = open(&fixture);
    let context = egui::Context::default();
    workspace.set_native_extraction_form_attached(true);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    let form = workspace.native_extraction_form().unwrap();
    assert_eq!(form.action, "Extract");
    workspace.answer_native_extraction_form(form.serial, ExtractionFormAction::Continue, &context);
    assert!(workspace.extraction.metadata_review.is_none());
    finish_job(&mut workspace);
    if workspace.extraction.recheck {
        frame(&mut workspace);
        finish_job(&mut workspace);
    }
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Conflicts(_)
    ));
    assert_eq!(fs::read(out.join("one.txt")).unwrap(), b"keep me");
}

fn windows_plan(workspace: &mut ArchiveWorkspace) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    loop {
        // The text collector only sees painted shapes. Allow wrapped temporary
        // paths in both forms. The short-window tests scroll the actual pane.
        let rendered = super::frame_at_size(workspace, egui::vec2(1340., 1050.));
        if workspace.confirmed_selection().is_some() {
            return rendered;
        }
        assert!(
            rendered.contains("Checking paths") && std::time::Instant::now() < deadline,
            "{rendered}"
        );
        std::thread::yield_now();
    }
}

#[test]
fn windows_review_explains_output_limits_and_keeps_a_download_mark_warning_when_folded() {
    let fixture = archive(&[(b"notes.txt", b"alpha")]);
    let parent = folder(&fixture);
    let mut workspace = open(&fixture);
    workspace.windows_workspace = true;
    workspace.present_extraction(ExtractionScope::All, parent.clone(), false);
    workspace.extraction.expanded = true;
    let screen = windows_plan(&mut workspace);
    assert!(
        screen.contains("Keep the download mark when present"),
        "{screen}"
    );
    assert!(screen.contains("Output limits"), "{screen}");
    workspace.leave_out_download_mark = true;
    workspace.extraction.expanded = false;
    let screen = windows_plan(&mut workspace);
    assert!(screen.contains("Leave out the download mark"), "{screen}");
    assert!(!screen.contains("Keep the download mark when present"));
    assert!(!screen.contains("Output limits"));
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
}

#[test]
fn windows_pane_preview_matches_bytes_for_each_placement_and_layout() {
    for placement in [Placement::NewDirectory, Placement::ExistingDirectory] {
        for flatten in [true, false] {
            let fixture = archive(&[(b"Pictures/a.txt", b"alpha"), (b"other.txt", b"exclude")]);
            let parent = folder(&fixture);
            let mut workspace = open(&fixture);
            workspace.windows_workspace = true;
            workspace.selected_entries.insert(0);
            workspace.selected_folders.insert("Pictures".into());
            workspace.present_extraction(ExtractionScope::Selected, parent.clone(), false);
            workspace.extraction.placement = placement;
            workspace.extraction.placement_chosen = true;
            workspace.extraction_defaults.flatten = flatten;
            let root = workspace.extraction.target();
            let file = root.join(if flatten { "a.txt" } else { "Pictures/a.txt" });
            let screen = windows_plan(&mut workspace);
            assert!(
                screen.contains(&native_path::display(
                    &file.components().collect::<PathBuf>()
                )),
                "{screen}"
            );
            assert!(
                screen.contains("1 file") && !screen.contains("other.txt"),
                "{screen}"
            );
            assert_eq!(fs::read_dir(&parent).unwrap().count(), 0);
            workspace.submit_extraction_form(&egui::Context::default());
            finish_job(&mut workspace);
            report(&workspace);
            assert_eq!(fs::read(&file).unwrap(), b"alpha");
            assert!(!root.join("other.txt").exists());
        }
    }
}

#[test]
fn windows_pane_kept_folder_moves_the_planned_child_too() {
    let fixture = archive(&[(b"Pictures/a.txt", b"alpha")]);
    let parent = folder(&fixture);
    fs::create_dir(parent.join("Pictures")).unwrap();
    let mut workspace = open(&fixture);
    workspace.windows_workspace = true;
    workspace.present_extraction(ExtractionScope::All, parent.clone(), false);
    workspace.extraction_defaults.folders = ConflictChoice::KeepBoth;
    let path = parent.join(keep_both_name("Pictures", "")).join("a.txt");
    let screen = windows_plan(&mut workspace);
    assert!(screen.contains(&native_path::display(&path)), "{screen}");
    assert!(!path.exists());
    workspace.submit_extraction_form(&egui::Context::default());
    finish_job(&mut workspace);
    report(&workspace);
    assert_eq!(fs::read(path).unwrap(), b"alpha");
    assert!(!parent.join("Pictures/a.txt").exists());
}

#[test]
fn windows_pane_results_never_expand_a_matching_ancestor_or_an_empty_query_change() {
    let fixture = archive(&[(b"Pictures/one.txt", b"one"), (b"Pictures/two.txt", b"two")]);
    let parent = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    workspace.dispatch_command(WorkspaceCommand::SearchQuery("one".into()), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.primary_extraction().label, "Extract results");
    workspace.present_extraction(ExtractionScope::Results, parent.clone(), false);
    let screen = windows_plan(&mut workspace);
    assert!(
        screen.contains("one.txt") && !screen.contains("two.txt"),
        "{screen}"
    );
    workspace.query = "zero matches".into();
    assert!(workspace.confirmed_selection().is_none());
    workspace.submit_extraction_form(&context);
    assert!(!workspace.extraction_active());
    workspace.close_extraction_sheet();
    workspace.dispatch_command(WorkspaceCommand::SearchQuery("absent".into()), &context);
    finish_job(&mut workspace);
    assert!(!workspace.primary_extraction().enabled);
    workspace.prepare_primary_extraction(&context);
    assert!(!workspace.extraction.open);
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
}

#[test]
fn windows_pane_rechecks_the_plan_when_the_source_or_selection_changes() {
    let fixture = archive(&[(b"one.txt", b"one"), (b"two.txt", b"two")]);
    let parent = folder(&fixture);
    let mut workspace = open(&fixture);
    workspace.windows_workspace = true;
    workspace.selected_entries.insert(0);
    workspace.present_extraction(ExtractionScope::Selected, parent.clone(), false);
    windows_plan(&mut workspace);
    workspace.source_changed = true;
    assert!(workspace.confirmed_selection().is_none());
    workspace.source_changed = false;
    workspace.selected_entries = BTreeSet::from([1]);
    assert!(workspace.confirmed_selection().is_none());
    assert!(frame(&mut workspace).contains("The scope changed"));
    workspace.selected_entries = BTreeSet::from([0]);
    assert!(workspace.confirmed_selection().is_none());
    workspace.close_extraction_sheet();
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
}

#[test]
fn windows_pane_changing_a_pin_rechecks_the_plan_and_cancel_keeps_both_destinations_empty() {
    let fixture = archive(&[(b"one.txt", b"one"), (b"two.txt", b"two")]);
    let first = folder(&fixture);
    let next = fixture.directory.join("旅行");
    fs::create_dir(&next).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    workspace.selected_entries.insert(0);
    workspace.run_menu_command(MenuCommand::ExtractTo(first.clone()), &context);
    assert_eq!(workspace.extraction.scope, ExtractionScope::Selected);
    assert!(windows_plan(&mut workspace).contains(&native_path::display(&first.join("one.txt"))));
    workspace.extraction.expanded = true;
    workspace.run_menu_command(MenuCommand::ExtractTo(next.clone()), &context);
    assert!(workspace.extraction.expanded);
    assert!(workspace.confirmed_selection().is_none());
    let screen = windows_plan(&mut workspace);
    assert_eq!(workspace.extraction.target(), next, "{screen}");
    assert!(
        screen.contains(&native_path::display(&next.join("one.txt"))),
        "{screen}"
    );
    workspace.close_extraction_sheet();
    assert_eq!(workspace.selected_entries, BTreeSet::from([0]));
    for root in [&first, &next] {
        assert_eq!(fs::read_dir(root).unwrap().count(), 0);
    }
}

#[test]
fn windows_pane_review_never_writes_if_the_last_collision_disappears() {
    let fixture = archive(&[(b"one.txt", b"new")]);
    let parent = folder(&fixture);
    let path = parent.join("one.txt");
    fs::write(&path, "original").unwrap();
    let mut workspace = open(&fixture);
    workspace.windows_workspace = true;
    workspace.present_extraction(ExtractionScope::All, parent, false);
    let screen = windows_plan(&mut workspace);
    assert!(screen.contains("Review conflicts"), "{screen}");
    fs::rename(&path, fixture.directory.join("saved.txt")).unwrap();
    workspace.submit_extraction_form(&egui::Context::default());
    finish_job(&mut workspace);
    assert!(!path.exists());
    assert!(conflicts(&mut workspace).rows.is_empty());
    workspace.close_extraction_sheet();
    assert!(!path.exists());
}

#[test]
fn windows_pane_pending_delete_is_reviewable_until_undo() {
    let fixture = archive(&[(b"keep.txt", b"a"), (b"gone.txt", b"b")]);
    let before = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    workspace.edit(
        EditAction::Delete {
            ids: BTreeSet::from([1]),
            folders: BTreeSet::new(),
            staged: BTreeSet::new(),
        },
        &context,
    );
    finish_job(&mut workspace);
    let screen = frame(&mut workspace);
    assert!(
        screen.contains("1 pending change") && screen.contains("Review deletions (1)"),
        "{screen}"
    );
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(!frame(&mut workspace).contains("Review deletions"));
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
}

#[test]
fn windows_result_placement_follows_matching_outputs_not_the_selection() {
    let fixture = archive(&[(b"Photos/one.txt", b"first"), (b"Other/two.txt", b"second")]);
    let parent = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    workspace.dispatch_command(WorkspaceCommand::SearchQuery("one".into()), &context);
    finish_job(&mut workspace);
    workspace.present_extraction(ExtractionScope::Results, parent.clone(), false);
    windows_plan(&mut workspace);
    assert_eq!(workspace.extraction.target(), parent);
    assert_eq!(
        workspace.extraction.top_level,
        TopLevel::One {
            name: "Photos".into(),
            folder: true
        }
    );
    workspace.extraction_defaults.flatten = true;
    windows_plan(&mut workspace);
    assert_eq!(workspace.extraction.target(), parent);
    workspace.close_extraction_sheet();

    workspace.dispatch_command(WorkspaceCommand::SearchQuery("txt".into()), &context);
    finish_job(&mut workspace);
    workspace.extraction_defaults.flatten = false;
    workspace.selected_entries.insert(0);
    workspace.present_extraction(ExtractionScope::Results, parent.clone(), false);
    windows_plan(&mut workspace);
    assert_ne!(workspace.extraction.target(), parent);
    assert_eq!(workspace.extraction.top_level, TopLevel::Several);
    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction.placement_chosen = true;
    let screen = windows_plan(&mut workspace);
    assert_eq!(workspace.extraction.target(), parent);
    assert!(
        screen.contains("one.txt") && screen.contains("two.txt"),
        "{screen}"
    );
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
}

#[test]
fn windows_full_extraction_preference_starts_each_new_review_but_browse_keeps_the_current_form() {
    let fixture = archive(&[(b"one.txt", b"first")]);
    let parent = folder(&fixture);
    let mut workspace = open(&fixture);
    workspace.windows_workspace = true;
    let settings = fixture.directory.join("settings.json");
    fs::write(&settings, r#"{"extraction_options":true}"#).unwrap();
    workspace.stored = arcforge_core::settings::Settings::load(&settings).unwrap();
    workspace.present_extraction(ExtractionScope::All, parent.clone(), false);
    assert!(workspace.extraction.expanded);
    workspace.extraction.expanded = false;
    workspace.present_extraction(ExtractionScope::All, parent.clone(), true);
    assert!(!workspace.extraction.expanded);
    workspace.close_extraction_sheet();
    workspace.present_extraction(ExtractionScope::All, parent, false);
    assert!(workspace.extraction.expanded);
}

#[test]
fn windows_output_filters_belong_to_the_expanded_plan() {
    let fixture = archive(&[(b"one.txt", b"alpha")]);
    let mut workspace = open(&fixture);
    workspace.windows_workspace = true;
    workspace.present_extraction(ExtractionScope::All, folder(&fixture), false);
    assert!(!windows_plan(&mut workspace).contains("Filters…"));
    workspace.extraction.expanded = true;
    let screen = windows_plan(&mut workspace);
    assert!(screen.contains("Filters…"), "{screen}");
}

pub(super) fn windows_filter_preview(workspace: &mut ArchiveWorkspace, expected: &str) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    loop {
        let rendered = frame(workspace);
        assert!(workspace.confirmed_selection().is_none());
        if rendered.contains(expected) {
            return rendered;
        }
        assert!(
            rendered.contains("Checking paths") && std::time::Instant::now() < deadline,
            "{rendered}"
        );
        std::thread::yield_now();
    }
}

#[test]
fn windows_output_filters_preview_cancel_and_apply_without_changing_the_selection() {
    let fixture = archive(&[
        (b"Illustrations/Alpine lake.png", b"alpha"),
        (b"Illustrations/Blue hour.png", b"beta"),
        (b"Illustrations/First light.png", b"gamma"),
        (b"Illustrations/Pine valley.png", b"delta"),
    ]);
    let parent = folder(&fixture);
    let mut workspace = open(&fixture);
    workspace.windows_workspace = true;
    workspace.selected_entries.extend([0, 1, 2]);
    workspace.present_extraction(ExtractionScope::Selected, parent.clone(), false);
    workspace.extraction.expanded = true;
    let selected = workspace.selected_entries.clone();
    assert!(windows_plan(&mut workspace).contains("3 files"));
    for apply in [false, true] {
        let edit = workspace.extraction.pane.as_mut().unwrap().edit_filter();
        edit.include = "*.png".into();
        edit.exclude = "First light.png".into();
        let screen = windows_filter_preview(&mut workspace, "2 files to extract");
        assert!(screen.contains("9 B"), "{screen}");
        assert_eq!(workspace.selected_entries, selected);
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 0);
        if !apply {
            assert!(workspace.back_from_output_filters());
            assert!(windows_plan(&mut workspace).contains("3 files"));
            continue;
        }
        workspace.extraction.pane.as_mut().unwrap().apply_filter();
    }
    workspace.extraction.expanded = false;
    let preview = windows_plan(&mut workspace);
    assert!(preview.contains("Exclude: First light.png"), "{preview}");
    assert!(preview.contains("2 files"));
    assert_eq!(workspace.selected_entries, selected);
    workspace.submit_extraction_form(&egui::Context::default());
    finish_job(&mut workspace);
    report(&workspace);
    let dir = parent.join("Illustrations");
    assert_eq!(fs::read(dir.join("Alpine lake.png")).unwrap(), b"alpha");
    assert_eq!(fs::read(dir.join("Blue hour.png")).unwrap(), b"beta");
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
}

#[test]
fn windows_output_filters_never_widen_a_zero_match_or_reuse_cancelled_placement() {
    let fixture = archive(&[(b"one.txt", b"first"), (b"two.jpg", b"second")]);
    let parent = folder(&fixture);
    let mut workspace = open(&fixture);
    workspace.windows_workspace = true;
    workspace.present_extraction(ExtractionScope::All, parent.clone(), false);
    workspace.extraction.expanded = true;
    windows_plan(&mut workspace);
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);
    workspace
        .extraction
        .pane
        .as_mut()
        .unwrap()
        .edit_filter()
        .include = "*.txt".into();
    windows_filter_preview(&mut workspace, "1 file to extract");
    assert_eq!(workspace.extraction.placement, Placement::ExistingDirectory);
    workspace
        .extraction
        .pane
        .as_mut()
        .unwrap()
        .edit_filter()
        .include = "*.missing".into();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    while frame(&mut workspace).contains("Checking paths") {
        assert!(std::time::Instant::now() < deadline);
    }
    assert!(workspace.confirmed_selection().is_none());
    assert!(workspace.back_from_output_filters());
    assert!(windows_plan(&mut workspace).contains("2 files"));
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
}

#[test]
fn windows_skipping_the_only_empty_folder_disables_extraction_until_restored() {
    let fixture = archive(&[(b"Exports/", b""), (b"unrelated.txt", b"elsewhere")]);
    let parent = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    let row = workspace
        .rows
        .iter()
        .position(|row| row.folder.is_some())
        .unwrap();
    workspace.select_row(row, egui::Modifiers::NONE);
    workspace.present_extraction(ExtractionScope::Selected, parent.clone(), false);
    assert!(windows_plan(&mut workspace).contains("1 folder"));
    workspace.extraction_defaults.skip_empty_folders = true;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    let screen = loop {
        let rendered = frame(&mut workspace);
        if !rendered.contains("Checking paths") {
            break rendered;
        }
        assert!(std::time::Instant::now() < deadline, "{rendered}");
        std::thread::yield_now();
    };
    assert!(workspace.confirmed_selection().is_none(), "{screen}");
    assert!(screen.contains("produce no output"), "{screen}");
    assert_eq!(workspace.selection_count(), 1);
    workspace.extraction_defaults.skip_empty_folders = false;
    assert!(windows_plan(&mut workspace).contains("1 folder"));
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
}

#[test]
fn windows_show_extracted_files_applies_only_to_the_confirmed_draft() {
    let fixture = archive(&[(b"notes.txt", b"alpha")]);
    let parent = folder(&fixture);
    let mut workspace = open(&fixture);
    workspace.windows_workspace = true;
    let desktop = super::post_actions::desktop(&mut workspace, &fixture.directory);
    let context = egui::Context::default();
    let size = egui::vec2(1340., 1050.);
    for pass in 0..2 {
        workspace.present_extraction(ExtractionScope::All, parent.clone(), false);
        workspace.extraction.expanded = true;
        let screen = windows_plan(&mut workspace);
        assert!(screen.contains("Show extracted files"), "{screen}");
        let rendered = native_workspace_frame(&context, &mut workspace, size, pass * 6, vec![]);
        let button = painted_text_rect(&rendered, "Show extracted files")
            .unwrap()
            .0;
        click_workspace(
            &context,
            &mut workspace,
            size,
            button.center(),
            egui::PointerButton::Primary,
            pass * 6 + 1,
        );
        workspace.extraction.expanded = false;
        workspace.present_extraction(ExtractionScope::All, parent.clone(), true);
        let folded = windows_plan(&mut workspace);
        assert!(folded.contains("Show extracted files"), "{folded}");
        assert!(desktop.asked.lock().unwrap().revealed.is_empty());
        if pass == 0 {
            workspace.close_extraction_sheet();
            assert_eq!(fs::read_dir(&parent).unwrap().count(), 0);
        }
    }
    let destination = workspace.extraction.target();
    workspace.submit_extraction_form(&context);
    finish_job(&mut workspace);
    report(&workspace);
    assert_eq!(fs::read(destination.join("notes.txt")).unwrap(), b"alpha");
    workspace.close_extraction_sheet();
    super::post_actions::finish(&mut workspace, &context);
    let asked = desktop.asked.lock().unwrap();
    // Finder selects the retained files. Other desktops open their folder.
    let expected = if cfg!(target_os = "macos") {
        destination.join("notes.txt")
    } else {
        destination
    };
    assert_eq!(asked.revealed, [expected]);
    assert!(asked.trashed.is_empty());
}

#[test]
fn windows_folded_review_labels_the_measured_output_and_keeps_paths_reachable() {
    let fixture = archive(&[
        (b"images/a.txt", b"alpha"),
        (b"images/b.txt", b"beta"),
        (b"other.txt", b"excluded"),
    ]);
    let parent = folder(&fixture).join("Field notes from the September research trip");
    fs::create_dir(&parent).unwrap();
    let mut workspace = open(&fixture);
    workspace.windows_workspace = true;
    workspace.selected_entries.extend([0, 1]);
    workspace.present_extraction(ExtractionScope::Selected, parent.clone(), false);
    workspace.extraction.expanded = false;
    let screen = windows_plan(&mut workspace);
    for text in [
        "Selection · 9 B",
        "Show all",
        "a.txt",
        "b.txt",
        "More options",
    ] {
        assert!(screen.contains(text), "{text} missing in {screen}");
    }
    check_short_review(
        &mut workspace,
        &["Show all", "a.txt", "b.txt", "More options"],
    );
    assert!(!workspace.extraction.expanded);
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
}

#[test]
fn windows_review_exposes_the_default_as_a_disabled_preset_picker() {
    let fixture = archive(&[(b"one.txt", b"alpha"), (b"two.txt", b"beta")]);
    let mut workspace = open(&fixture);
    workspace.windows_workspace = true;
    workspace.selected_entries.insert(0);
    workspace.present_extraction(ExtractionScope::Selected, folder(&fixture), false);
    workspace.extraction.expanded = false;
    let context = egui::Context::default();
    context.enable_accesskit();
    let size = egui::vec2(1024., 624.);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let tree = output.platform_output.accesskit_update.unwrap();
    let label = crate::row_menu::popup_name(context.os(), "Preset", "Default");
    assert!(tree.nodes.iter().any(|(_, node)| {
        node.role() == egui::accesskit::Role::ComboBox
            && node.label() == Some(label.as_str())
            && node.value() == Some("Default")
            && node.is_disabled()
    }));
}

#[test]
fn windows_review_shows_the_default_and_current_count_before_extracting() {
    let fixture = archive(&[
        (b"images/a.txt", b"alpha"),
        (b"images/b.txt", b"beta"),
        (b"images/c.txt", b"delta"),
        (b"other.txt", b"excluded"),
    ]);
    let parent = folder(&fixture);
    let mut workspace = open(&fixture);
    workspace.windows_workspace = true;
    workspace.selected_entries.extend([0, 1, 2]);
    workspace.present_extraction(ExtractionScope::Selected, parent.clone(), false);
    workspace.extraction.expanded = false;
    let screen = windows_plan(&mut workspace);
    for text in [
        "Selection · 14 B",
        "Preset",
        "Default",
        "Show all",
        "+ 1 more",
    ] {
        assert!(screen.contains(text), "{text} missing in {screen}");
    }
    assert_eq!(
        workspace.reviewed_selection_summary().as_deref(),
        Some("3 files selected · 14 B")
    );
    workspace.selected_entries.remove(&2);
    assert_eq!(workspace.reviewed_selection_summary(), None);
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
}

#[test]
fn windows_short_draft_scrolls_to_more_options_without_moving_cancel() {
    let fixture = archive(&[(b"notes.txt", b"alpha")]);
    let parent = folder(&fixture);
    let mut workspace = open(&fixture);
    workspace.windows_workspace = true;
    let _desktop = super::post_actions::desktop(&mut workspace, &fixture.directory);
    workspace.present_extraction(ExtractionScope::All, parent.clone(), false);
    workspace.extraction.expanded = true;
    windows_plan(&mut workspace);
    check_short_review(&mut workspace, &["Show extracted files", "Output limits"]);
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
}

fn check_short_review(workspace: &mut ArchiveWorkspace, labels: &[&str]) {
    let context = egui::Context::default();
    configure_style(&context);
    let size = egui::vec2(1100., 680.);
    let mut cancel = None;
    let mut remaining = labels.to_vec();
    for frame_index in 0..36 {
        let events = if frame_index >= 3 {
            vec![
                egui::Event::PointerMoved(egui::pos2(935., 355.)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0., -36.),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Trackpad,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        } else {
            vec![]
        };
        let frame = native_workspace_frame(&context, workspace, size, frame_index, events);
        if frame_index < 2 {
            continue;
        }
        remaining.retain(|text| {
            !painted_text_rect(&frame, text).is_some_and(|(r, c)| c.expand(1.).contains_rect(r))
        });
        let (button, clip) = painted_text_rect(&frame, "Cancel").unwrap();
        assert!(clip.expand(1.).contains_rect(button));
        assert_eq!(*cancel.get_or_insert(button), button);
        if remaining.is_empty() {
            break;
        }
    }
    assert!(remaining.is_empty(), "unreachable labels: {remaining:?}");
    assert!(workspace.confirmed_selection().is_some());
}
