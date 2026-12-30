//! Run the opening review of #1203 against the same ZIP as the packaged Mac.
//! Each case owns a fresh directory. Python checks the resulting files
//! independently of the Rust reader that planned and performed the work.

use super::*;
use std::process::Command;

#[test]
fn macos_the_effective_folder_plan_cannot_create_a_wrapper_just_for_metadata() {
    let member = mac_metadata::finder_member();
    let context = egui::Context::default();
    for choice in [
        AppleDoubleChoice::Apply,
        AppleDoubleChoice::Skip,
        AppleDoubleChoice::Keep,
    ] {
        let fixture = archive(&[(b"Exports/", b""), (b"._Exports", &member)]);
        let source = fs::read(&fixture.path).unwrap();
        let parent = folder(&fixture);
        let mut workspace = open(&fixture);
        workspace.apple_double_policy = AppleDoublePolicy::Always(choice);
        workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
        workspace.extraction.placement = Placement::NewDirectory;
        workspace.extraction.name_input = "Review".into();
        workspace.extraction.destination = parent.join("Review");
        workspace.extraction.placement_chosen = true;
        workspace.extraction_defaults.skip_empty_folders = true;
        extract(&mut workspace, &context);
        if choice == AppleDoubleChoice::Keep {
            assert_eq!(names(&parent), ["Review"]);
            assert_eq!(names(&parent.join("Review")), ["._Exports"]);
            assert_eq!(fs::read(parent.join("Review/._Exports")).unwrap(), member);
        } else {
            assert!(names(&parent).is_empty(), "{choice:?} created a wrapper");
            let ExtractionState::Finished(Err(error)) = &workspace.extraction.state else {
                panic!("expected an empty layout error: {}", workspace.status);
            };
            assert!(
                error
                    .to_string()
                    .contains("leaves out every selected folder"),
                "{error}"
            );
        }
        assert_eq!(fs::read(&fixture.path).unwrap(), source);
    }
}

#[test]
fn macos_a_directory_record_in_a_list_includes_its_children_in_the_layout_and_limits() {
    use ExtractionFormAction as A;
    let fixture = archive(&[
        (b"Exports/", b""),
        (b"Exports/Zero.txt", b""),
        (b"Notes/", b""),
        (b"Notes/Today.txt", b"note"),
    ]);
    let parent = folder(&fixture);
    let context = egui::Context::default();
    for mode in [ViewMode::List, ViewMode::FlatList] {
        let mut workspace = open(&fixture);
        workspace.set_view(mode, &context);
        finish_job(&mut workspace);
        workspace.set_native_extraction_form_attached(true);
        workspace.mark_row(&RowKey::Entry(0), true);
        workspace.review_extraction_parent(ExtractionScope::Selected, parent.clone(), false);
        let serial = workspace.native_extraction_form().unwrap().serial;
        for action in [
            A::Options(true),
            A::ShowLimits(true),
            A::SkipEmptyFolders(true),
            A::Flatten(true),
        ] {
            workspace.answer_native_extraction_form(serial, action, &context);
            assert!(workspace.native_extraction_form().unwrap().can_continue);
        }
        workspace.mark_row(&RowKey::Entry(2), true);
        let form = workspace.native_extraction_form().unwrap();
        assert!(
            form.limits.contains("Recorded size: 4 B"),
            "{}",
            form.limits
        );
        workspace.mark_row(&RowKey::Entry(3), true);
        let form = workspace.native_extraction_form().unwrap();
        assert!(
            form.limits.contains("Recorded size: 4 B"),
            "{}",
            form.limits
        );
    }
    assert!(names(&parent).is_empty());
}

#[test]
fn macos_the_worker_keeps_an_empty_layout_from_creating_a_wrapper_above_the_summary_limit() {
    let folders: Vec<_> = (0..=ArchiveWorkspace::MAX_SELECTION_SUMMARY)
        .map(|index| format!("Group-{index}/"))
        .collect();
    let mut entries: Vec<(&[u8], &[u8])> = folders
        .iter()
        .map(|name| (name.as_bytes(), &b""[..]))
        .collect();
    entries.push((b"Keep.txt", b"unselected"));
    let fixture = archive(&entries);
    let source = fs::read(&fixture.path).unwrap();
    let parent = folder(&fixture);
    let context = egui::Context::default();
    for flatten in [true, false] {
        let mut workspace = open(&fixture);
        workspace.selected_folders.extend(folders.iter().cloned());
        workspace.review_extraction_parent(ExtractionScope::Selected, parent.clone(), false);
        workspace.extraction.placement = Placement::NewDirectory;
        workspace.extraction.placement_chosen = true;
        workspace.extraction_defaults.flatten = flatten;
        workspace.extraction_defaults.skip_empty_folders = !flatten;
        extract(&mut workspace, &context);
        let ExtractionState::Finished(Err(error)) = &workspace.extraction.state else {
            panic!("expected an empty layout error: {}", workspace.status);
        };
        assert!(
            error
                .to_string()
                .contains("leaves out every selected folder"),
            "{error}"
        );
        assert!(names(&parent).is_empty());
    }
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
}

#[test]
fn macos_skipping_the_only_empty_folder_never_creates_a_wrapper() {
    use ExtractionFormAction as A;
    let fixture = archive(&[(b"Exports/", b""), (b"Notes.txt", b"")]);
    let source = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let parent = folder(&fixture);
    let mut workspace = open(&fixture);
    workspace.set_native_extraction_form_attached(true);
    workspace.mark_row(&RowKey::Folder("Exports/".into()), true);
    workspace.review_extraction_parent(ExtractionScope::Selected, parent.clone(), false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    let change = |workspace: &mut ArchiveWorkspace, action| {
        workspace.answer_native_extraction_form(serial, action, &context);
        workspace
            .native_extraction_form()
            .expect("editing the same extraction")
    };
    change(&mut workspace, A::Options(true));
    change(&mut workspace, A::NewFolder(true));
    change(&mut workspace, A::FolderName("Review".into()));
    let excluded = change(&mut workspace, A::SkipEmptyFolders(true));
    assert!(!excluded.can_continue && excluded.note.contains("Leave out empty folders"));
    assert!(!excluded.all);
    // Stale command events must be harmless in either presentation.
    for expanded in [false, true] {
        let form = change(&mut workspace, A::Options(expanded));
        assert!(form.note.contains("Nothing to extract"), "{}", form.note);
        assert!(!form.can_continue);
        for action in [A::ShowAll, A::Continue] {
            change(&mut workspace, action);
            assert!(workspace.extraction.request.is_none());
            assert!(workspace.extraction.job.is_none());
            assert!(names(&parent).is_empty());
        }
    }
    // A file of zero bytes is still an output.
    assert!(change(&mut workspace, A::ScopeAll(true)).can_continue);
    assert!(!change(&mut workspace, A::ScopeAll(false)).can_continue);
    assert!(change(&mut workspace, A::SkipEmptyFolders(false)).can_continue);
    let flat = change(&mut workspace, A::Flatten(true));
    assert!(!flat.can_continue && flat.note.contains("Nothing to extract"));
    let included = change(&mut workspace, A::Flatten(false));
    assert!(included.can_continue && !included.all);
    assert_eq!(included.folder_name, "Review");
    change(&mut workspace, A::NewFolder(false));
    change(&mut workspace, A::Options(false));
    workspace.answer_native_extraction_form(serial, A::Continue, &context);
    finish_job(&mut workspace);
    assert!(report(&workspace).is_complete());
    assert_eq!(report(&workspace).files_written, 0);
    assert_eq!(report(&workspace).directories_created, 1);
    assert_eq!(names(&parent), ["Exports"]);
    assert!(names(&parent.join("Exports")).is_empty());
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
}

#[test]
fn macos_empty_folder_checks_keep_zero_byte_members_and_inferred_parents_distinct() {
    use ExtractionFormAction as A;
    let fixture = archive(&[(b"Reports/Exports/", b""), (b"Other/Zero.txt", b"")]);
    let mut workspace = open(&fixture);
    let context = egui::Context::default();
    workspace.set_native_extraction_form_attached(true);
    workspace.mark_row(&RowKey::Folder("Reports/".into()), true);
    workspace.review_extraction_parent(ExtractionScope::Selected, folder(&fixture), false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    workspace.answer_native_extraction_form(serial, A::Options(true), &context);
    workspace.answer_native_extraction_form(serial, A::SkipEmptyFolders(true), &context);
    assert!(!workspace.native_extraction_form().unwrap().can_continue);
    workspace.mark_row(&RowKey::Folder("Other/".into()), true);
    assert!(workspace.native_extraction_form().unwrap().can_continue);
    let fixture = archive(&[(b"Exports/", b"")]);
    let mut workspace = open(&fixture);
    workspace.set_native_extraction_form_attached(true);
    workspace.review_extraction_parent(ExtractionScope::All, folder(&fixture), false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    workspace.answer_native_extraction_form(serial, A::SkipEmptyFolders(true), &context);
    assert!(!workspace.native_extraction_form().unwrap().can_continue);
}

#[test]
fn macos_limits_measure_only_the_current_parent_without_changing_the_draft() {
    use ExtractionFormAction as A;
    let fixture = archive(&[(b"one.txt", b"one"), (b"two.txt", b"second")]);
    let parent = folder(&fixture);
    let missing = fixture.directory.join("offline");
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.selected_entries.insert(0);
    workspace.set_native_extraction_form_attached(true);
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    for action in [
        A::Options(true),
        A::NewFolder(true),
        A::FolderName("Prints".into()),
        A::ShowLimits(true),
    ] {
        workspace.answer_native_extraction_form(serial, action, &context);
    }
    let pending = workspace.native_extraction_form().unwrap();
    assert!(pending.show_limits && pending.limits.contains("Checking"));
    let wait = |workspace: &mut ArchiveWorkspace| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            workspace.poll_background(&context);
            let form = workspace.native_extraction_form().unwrap();
            if !form.limits.contains("Checking") {
                break form;
            }
            assert!(std::time::Instant::now() < until, "{}", form.limits);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    let measured = wait(&mut workspace);
    assert!(
        measured.limits.contains("Free space")
            && measured.limits.contains("Reserve")
            && measured.limits.contains("Recorded size: 9 B"),
        "{}",
        measured.limits
    );
    workspace.answer_native_extraction_form(serial, A::ScopeAll(false), &context);
    let selected = workspace.native_extraction_form().unwrap();
    assert!(
        selected.limits.contains("Recorded size: 3 B"),
        "{}",
        selected.limits
    );
    workspace.answer_native_extraction_form(serial, A::ShowLimits(false), &context);
    let back = workspace.native_extraction_form().unwrap();
    assert!(!back.show_limits && !back.all);
    assert_eq!(back.folder_name, "Prints");
    workspace.answer_native_extraction_form(serial, A::ShowLimits(true), &context);
    workspace.poll_background(&context);
    // Even a pending answer for the original parent must be discarded.
    let (stalled, response) = std::sync::mpsc::channel();
    workspace.extraction.space = crate::extraction_space::Disclosure::Reading {
        response,
        deadline: std::time::Instant::now() + std::time::Duration::from_secs(60),
    };
    workspace.review_extraction_parent(ExtractionScope::Selected, missing.clone(), true);
    let changed = workspace.native_extraction_form().unwrap();
    assert!(changed.show_limits && changed.limits.contains("Checking"));
    assert_eq!(changed.folder_name, "Prints");
    workspace.answer_native_extraction_form(serial, A::ShowLimits(false), &context);
    let offline = wait(&mut workspace);
    assert!(
        offline.show_limits && offline.limits.contains("unavailable"),
        "{}",
        offline.limits
    );
    assert!(!offline.limits.contains("Reserve"));
    assert!(stalled.send(None).is_err());
    workspace.review_extraction_parent(ExtractionScope::Selected, parent.clone(), true);
    let recovered = wait(&mut workspace);
    assert!(recovered.limits.contains("Reserve"), "{}", recovered.limits);
    let (late, response) = std::sync::mpsc::channel();
    workspace.extraction.space = crate::extraction_space::Disclosure::Reading {
        response,
        deadline: std::time::Instant::now(),
    };
    workspace.poll_background(&context);
    assert!(
        workspace
            .native_extraction_form()
            .unwrap()
            .limits
            .contains("unavailable")
    );
    assert!(late.send(None).is_err());
    assert!(!missing.exists() && names(&parent).is_empty());
}

#[test]
fn macos_the_download_mark_choice_belongs_to_one_extraction() {
    use ExtractionFormAction as A;
    use arcforge_core::archive::DownloadMarkOutcome;

    let fixture = archive(&[(b"Folder/Notes.txt", b"notes")]);
    let parent = folder(&fixture);
    let second = fixture.directory.join("second");
    fs::create_dir(&second).unwrap();
    const MARK: &str = "0081;65000000;ArcForgeTest;";
    assert!(download_mark::set(&fixture.path, MARK));
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.set_native_extraction_form_attached(true);
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    let first = workspace.native_extraction_form().unwrap();
    assert!(first.keep_download_mark);
    workspace.answer_native_extraction_form(first.serial, A::KeepDownloadMark(false), &context);
    assert!(
        workspace
            .native_extraction_form()
            .unwrap()
            .keep_download_mark
    );
    workspace.answer_native_extraction_form(first.serial, A::Options(true), &context);
    workspace.answer_native_extraction_form(first.serial, A::KeepDownloadMark(false), &context);
    workspace.answer_native_extraction_form(first.serial, A::Options(false), &context);
    let compact = workspace.native_extraction_form().unwrap();
    assert!(!compact.keep_download_mark && compact.note.contains("trust"));
    workspace.review_extraction_parent(ExtractionScope::All, second.clone(), true);
    let moved = workspace.native_extraction_form().unwrap();
    assert!(!moved.keep_download_mark);
    workspace.answer_native_extraction_form(moved.serial, A::Cancel, &context);
    assert!(!workspace.leave_out_download_mark);
    assert!(names(&parent).is_empty() && names(&second).is_empty());
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    let after_cancel = workspace.native_extraction_form().unwrap();
    assert!(after_cancel.keep_download_mark);
    workspace.answer_native_extraction_form(after_cancel.serial, A::Cancel, &context);

    // A one-time choice can also restore protection under an existing preference.
    workspace.leave_out_download_mark = true;
    workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
    let fresh = workspace.native_extraction_form().unwrap();
    assert!(!fresh.keep_download_mark);
    workspace.answer_native_extraction_form(fresh.serial, A::Options(true), &context);
    workspace.answer_native_extraction_form(fresh.serial, A::KeepDownloadMark(true), &context);
    workspace.answer_native_extraction_form(first.serial, A::KeepDownloadMark(false), &context);
    assert!(
        workspace
            .native_extraction_form()
            .unwrap()
            .keep_download_mark
    );
    start_default_extraction(&mut workspace, &context);
    finish_job(&mut workspace);
    assert!(workspace.leave_out_download_mark);
    let result = report(&workspace);
    assert_eq!(result.download_mark, DownloadMarkOutcome::Kept);
    assert!(
        extraction_report::counts_lines(result)
            .iter()
            .any(|line| line == "Download mark kept.")
    );
    let root = workspace.extraction.target();
    for path in [root.join("Folder"), root.join("Folder/Notes.txt")] {
        assert_eq!(download_mark::get(&path).as_deref(), Some(MARK));
    }
    assert_eq!(fs::read(root.join("Folder/Notes.txt")).unwrap(), b"notes");
    assert_eq!(download_mark::get(&fixture.path).as_deref(), Some(MARK));
    workspace.close_extraction_sheet();
    workspace.review_extraction_parent(ExtractionScope::All, second, false);
    assert!(
        !workspace
            .native_extraction_form()
            .unwrap()
            .keep_download_mark
    );
}

#[test]
fn macos_show_all_keeps_the_explicit_choice_over_an_opposing_preset() {
    use ExtractionFormAction as A;
    use arcforge_core::archive::DownloadMarkOutcome;
    use arcforge_core::archive::preset::{DestinationPolicy, ExtractPreset, Preset};
    const MARK: &str = "0081;65000000;ArcForgeTest;";
    for keep in [false, true] {
        let fixture = archive(&[(b"Notes.txt", b"notes")]);
        assert!(download_mark::set(&fixture.path, MARK));
        let parent = folder(&fixture);
        let mut settings = Settings::default();
        let mut presets = settings.presets();
        presets
            .add(
                "Unpack",
                Preset::Extract(ExtractPreset {
                    destination: Some(DestinationPolicy::Folder(parent.clone())),
                    placement: Some(Placement::ExistingDirectory),
                    preserve_metadata: Some(false),
                    leave_out_download_mark: Some(true),
                    ..ExtractPreset::default()
                }),
            )
            .unwrap();
        settings.set_presets(&presets);
        let file = fixture.directory.join("settings.json");
        settings.save(&file).unwrap();
        let context = egui::Context::default();
        let mut workspace = open(&fixture);
        workspace.load_settings(file, &context);
        workspace.set_native_extraction_form_attached(true);
        workspace.dispatch_command(
            WorkspaceCommand::ExtractWith(PresetChoice::Listed(0)),
            &context,
        );
        let form = workspace.native_extraction_form().unwrap();
        assert!(!form.keep_download_mark && !workspace.leave_out_download_mark);
        if keep {
            workspace.answer_native_extraction_form(form.serial, A::Options(true), &context);
            workspace.answer_native_extraction_form(
                form.serial,
                A::KeepDownloadMark(true),
                &context,
            );
        }
        workspace.answer_native_extraction_form(form.serial, A::ShowAll, &context);
        finish_job(&mut workspace);
        assert_eq!(proposals(&workspace).actions[0].label, "Extract");
        assert!(names(&parent).is_empty());
        workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
        finish_job(&mut workspace);
        let result = report(&workspace);
        assert_eq!(
            result.download_mark,
            if keep {
                DownloadMarkOutcome::Kept
            } else {
                DownloadMarkOutcome::LeftOut
            }
        );
        assert_eq!(fs::read(parent.join("Notes.txt")).unwrap(), b"notes");
        assert_eq!(
            download_mark::get(&parent.join("Notes.txt")).as_deref(),
            keep.then_some(MARK)
        );
        assert_eq!(download_mark::get(&fixture.path).as_deref(), Some(MARK));
    }
}

#[test]
fn macos_interrupted_extraction_reports_omitted_marks_on_retained_files() {
    use arcforge_core::archive::{DownloadMarkOutcome, IncompleteExtractionEntry};
    let mentions = |result: &ExtractionReport, line: &str| {
        extraction_report::counts_lines(result)
            .iter()
            .any(|text| text == line)
    };
    for status in [ExtractionStatus::Cancelled, ExtractionStatus::Failed] {
        let mut result = extraction_report(status);
        result.destination_created = false;
        result.download_mark = DownloadMarkOutcome::Kept;
        assert!(!mentions(&result, "Download mark kept."));
        result.download_mark = DownloadMarkOutcome::LeftOut;
        let omitted = "Download mark omitted for this extraction.";
        assert!(mentions(&result, omitted));
        result.files_written = 0;
        result.completed_entries.clear();
        result.incomplete = Some(IncompleteExtractionEntry {
            entry_id: 0,
            path: "Notes.txt".into(),
            bytes_written: 5,
            replacing: false,
        });
        assert!(mentions(&result, omitted));
        result.incomplete.as_mut().unwrap().replacing = true;
        assert!(!mentions(&result, omitted));
    }
}

fn wait_for_filter(workspace: &mut ArchiveWorkspace, context: &egui::Context, message: &str) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        workspace.poll_background(context);
        let form = workspace.native_extraction_form().unwrap();
        if form.note.contains(message) {
            break;
        }
        assert!(std::time::Instant::now() < until, "{}", form.note);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn macos_extraction_without_automation_does_not_offer_or_edit_a_filter() {
    use ExtractionFormAction as A;
    let fixture = archive(&[(b"one.txt", b"one")]);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.edition = arcforge_core::BuildVariant::Free.into();
    workspace.set_native_extraction_form_attached(true);
    workspace.review_extraction_parent(ExtractionScope::All, folder(&fixture), false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    for action in [
        A::Options(true),
        A::EditFilter,
        A::Include("*.png".into()),
        A::ApplyFilter,
    ] {
        workspace.answer_native_extraction_form(serial, action, &context);
    }
    let form = workspace.native_extraction_form().unwrap();
    assert!(!form.can_filter && !form.filter_active && form.filter.is_none());
    assert!(form.can_continue);
}

#[test]
fn macos_filtered_folder_skips_a_password_for_an_excluded_file() {
    use ExtractionFormAction as A;
    let fixture = Fixture::new(b"placeholder.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries_with_flags(&[
            (b"Art/lake.png", b"lake", 0),
            (b"Art/private.txt", b"locked payload placeholder", 1),
        ]),
    )
    .unwrap();
    let mut workspace = open(&fixture);
    let doc = workspace.document.as_ref().unwrap();
    assert!(password_prompt::needed(doc, doc.snapshot.entries.iter()));
    let context = egui::Context::default();
    workspace.set_native_extraction_form_attached(true);
    workspace.mark_row(&RowKey::Folder("Art/".into()), true);
    workspace.review_extraction_parent(ExtractionScope::Selected, folder(&fixture), false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    for action in [A::Options(true), A::EditFilter, A::Include("*.png".into())] {
        workspace.answer_native_extraction_form(serial, action, &context);
    }
    wait_for_filter(&mut workspace, &context, "1 to extract");
    workspace.answer_native_extraction_form(serial, A::ApplyFilter, &context);
    let target = workspace.extraction.target();
    start_default_extraction(&mut workspace, &context);
    finish_job(&mut workspace);
    assert_eq!(fs::read(target.join("Art/lake.png")).unwrap(), b"lake");
    assert!(!target.join("Art/private.txt").exists());
}

#[test]
fn macos_filter_titles_remain_distinct_when_a_saved_name_matches_a_builtin() {
    use ExtractionFormAction as A;
    use arcforge_core::archive::{FilterRule, FilterRules};
    let fixture = archive(&[(b"one.txt", b"one")]);
    let mut workspace = open(&fixture);
    let context = egui::Context::default();
    workspace.set_native_extraction_form_attached(true);
    let all = FilterRules::new(FilterRule::Everything, None);
    for name in ["Custom", "Preset filter"] {
        workspace.saved_filters.add(name, all.clone()).unwrap();
    }
    workspace.review_extraction_parent(ExtractionScope::All, folder(&fixture), false);
    workspace.extraction.filters = extraction_filter::Filters::from_preset(Some(&all));
    let serial = workspace.native_extraction_form().unwrap().serial;
    workspace.answer_native_extraction_form(serial, A::EditFilter, &context);
    let fields = workspace.native_extraction_form().unwrap().filter.unwrap();
    assert_eq!(
        fields.names.len(),
        fields.names.iter().collect::<BTreeSet<_>>().len()
    );
    assert_eq!(fields.names[fields.selected], "Preset filter");
    assert!(
        fields
            .names
            .iter()
            .any(|label| label.ends_with("Custom") && label != "Custom")
    );
    assert!(
        fields
            .names
            .iter()
            .any(|label| label.ends_with("Preset filter") && label != "Preset filter")
    );
}

#[test]
fn macos_extraction_intersects_the_draft_with_the_original_selection() {
    use ExtractionFormAction as A;
    let context = egui::Context::default();
    let fixture = archive(&[
        (b"Alpine lake.png", b"lake"),
        (b"Blue hour.png", b"blue"),
        (b"First light.png", b"dawn"),
        (b"Outside.png", b"unselected"),
        (b"Other.pdf", b"unselected PDF"),
    ]);
    let out = folder(&fixture);
    let mut workspace = open(&fixture);
    workspace.set_native_extraction_form_attached(true);
    for id in 0..3 {
        workspace.mark_row(&RowKey::Entry(id), true);
    }
    workspace.review_extraction_parent(ExtractionScope::Selected, out.clone(), false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    let send = |w: &mut ArchiveWorkspace, action| {
        w.answer_native_extraction_form(serial, action, &context)
    };
    send(&mut workspace, A::Options(true));
    send(&mut workspace, A::EditFilter);
    send(&mut workspace, A::Include("*.pdf".into()));
    wait_for_filter(&mut workspace, &context, "0 to extract");
    send(&mut workspace, A::ApplyFilter);
    assert!(!workspace.native_extraction_form().unwrap().can_continue);
    send(&mut workspace, A::Continue);
    assert!(workspace.extraction.request.is_none());
    assert_eq!(fs::read_dir(&out).unwrap().count(), 0);

    send(&mut workspace, A::EditFilter);
    send(&mut workspace, A::Include("*.png".into()));
    wait_for_filter(&mut workspace, &context, "3 to extract");
    send(&mut workspace, A::Cancel);
    assert!(!workspace.native_extraction_form().unwrap().can_continue);
    send(&mut workspace, A::RemoveFilter);
    assert_eq!(workspace.selected_entries, BTreeSet::from([0, 1, 2]));
    assert!(workspace.native_extraction_form().unwrap().can_continue);

    send(&mut workspace, A::EditFilter);
    send(&mut workspace, A::Include("*.png".into()));
    send(&mut workspace, A::Exclude("First light.png".into()));
    wait_for_filter(&mut workspace, &context, "2 to extract");
    let draft = workspace.native_extraction_form().unwrap();
    assert!(draft.note.contains("Blue hour.png") && draft.note.contains("Alpine lake.png"));
    assert!(!draft.note.contains("Outside.png"));
    send(&mut workspace, A::ApplyFilter);
    send(&mut workspace, A::ScopeAll(true));
    assert!(!workspace.native_extraction_form().unwrap().can_continue);
    wait_for_filter(&mut workspace, &context, "3 to extract");
    send(&mut workspace, A::ScopeAll(false));
    send(&mut workspace, A::Options(false));
    wait_for_filter(&mut workspace, &context, "2 to extract");
    let target = workspace.extraction.target();
    send(&mut workspace, A::Continue);
    finish_job(&mut workspace);
    assert_eq!(fs::read(target.join("Alpine lake.png")).unwrap(), b"lake");
    assert_eq!(fs::read(target.join("Blue hour.png")).unwrap(), b"blue");
    assert_eq!(fs::read_dir(&target).unwrap().count(), 2);
}

#[test]
fn macos_overlapping_folder_and_child_are_counted_once_and_stale_answers_cannot_extract() {
    use ExtractionFormAction as A;
    let fixture = archive(&[
        (b"Art/one.png", b"one"),
        (b"Art/sub/two.png", b"two"),
        (b"Art/other.txt", b"other"),
        (b"Artist/three.png", b"outside"),
    ]);
    let out = folder(&fixture);
    let mut workspace = open(&fixture);
    let context = egui::Context::default();
    workspace.set_native_extraction_form_attached(true);
    workspace.mark_row(&RowKey::Folder("Art/".into()), true);
    workspace.mark_row(&RowKey::Entry(1), true);
    workspace.review_extraction_parent(ExtractionScope::Selected, out.clone(), false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    for action in [A::Options(true), A::EditFilter, A::Include("*.png".into())] {
        workspace.answer_native_extraction_form(serial, action, &context);
    }
    wait_for_filter(&mut workspace, &context, "2 to extract");
    workspace.answer_native_extraction_form(serial, A::ApplyFilter, &context);
    workspace.clear_selection();
    workspace.mark_row(&RowKey::Entry(3), true);
    workspace.answer_native_extraction_form(serial, A::Continue, &context);
    assert!(workspace.extraction.request.is_none());
    wait_for_filter(&mut workspace, &context, "1 to extract");
    workspace.review_extraction_parent(ExtractionScope::Selected, out.clone(), true);
    workspace.answer_native_extraction_form(serial, A::RemoveFilter, &context);
    assert!(workspace.native_extraction_form().unwrap().filter_active);
    assert_eq!(fs::read_dir(out).unwrap().count(), 0);
}

fn proposals(workspace: &ArchiveWorkspace) -> NativeAlert {
    let form = &workspace.extraction;
    form.metadata_review
        .as_ref()
        .expect("the output list")
        .native_alert(
            &form.request.as_ref().unwrap().destination,
            workspace.appearance,
            true,
        )
}

#[test]
fn macos_show_all_never_turns_create_or_skip_into_an_unreviewed_replacement() {
    let context = egui::Context::default();
    for policy in [ConflictChoice::Replace, ConflictChoice::KeepNewer] {
        let fixture = Fixture::new(b"one.txt");
        fs::write(
            &fixture.path,
            stored_zip_records(&[(b"one.txt", b"mine", 0)], Some((1_600_000_000, 0o100644))),
        )
        .unwrap();
        let mut workspace = open(&fixture);
        let out = folder(&fixture);
        let path = out.join("one.txt");
        if policy == ConflictChoice::KeepNewer {
            fs::write(&path, b"recent").unwrap();
        }
        workspace.set_native_extraction_form_attached(true);
        workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
        workspace.extraction_defaults.files = policy;
        let serial = workspace.native_extraction_form().unwrap().serial;
        workspace.answer_native_extraction_form(serial, ExtractionFormAction::ShowAll, &context);
        finish_job(&mut workspace);
        let action = if policy == ConflictChoice::Replace {
            "Create"
        } else {
            "Skip"
        };
        let rows = proposals(&workspace).details.unwrap();
        assert!(rows.contains(&format!("{action} · one.txt")), "{rows}");
        fs::write(&path, b"someone else").unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000))
            .unwrap();
        workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
        finish_job(&mut workspace);
        assert_eq!(fs::read(&path).unwrap(), b"someone else");
        frame(&mut workspace);
        finish_job(&mut workspace);
        assert_eq!(proposals(&workspace).actions[0].label, "Review Conflicts…");
        workspace.answer_extraction_metadata(NativeAlertAnswer::Cancel, &context);
    }
}

#[test]
fn macos_only_the_changed_file_loses_its_replace_decision() {
    let context = egui::Context::default();
    for swap in [true, false] {
        let fixture = archive(&[(b"a.txt", b"first"), (b"b.txt", b"second")]);
        let out = folder(&fixture);
        let a = out.join("a.txt");
        let b = out.join("b.txt");
        fs::write(&a, b"old").unwrap();
        fs::write(&b, b"original").unwrap();
        let mut workspace = open(&fixture);
        workspace.set_native_extraction_form_attached(true);
        workspace.set_native_extraction_conflicts_attached(true);
        workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
        let serial = workspace.native_extraction_form().unwrap().serial;
        workspace.answer_native_extraction_form(
            serial,
            ExtractionFormAction::NewFolder(false),
            &context,
        );
        workspace.answer_native_extraction_form(serial, ExtractionFormAction::ShowAll, &context);
        finish_job(&mut workspace);
        workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
        let list = conflicts(&mut workspace);
        assert_eq!(list.rows.len(), 2);
        list.apply_to_all(ConflictChoice::Replace);
        workspace.apply_conflict_step(ConflictStep::Extract, &context);
        finish_job(&mut workspace);
        assert_eq!(proposals(&workspace).actions[0].label, "Extract");
        let original_date = fs::metadata(&a).unwrap().modified().unwrap();
        if swap {
            fs::rename(&a, fixture.directory.join("prior.txt")).unwrap();
        } else {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        fs::write(&a, b"new").unwrap();
        fs::File::options()
            .write(true)
            .open(&a)
            .unwrap()
            .set_modified(original_date)
            .unwrap();
        workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
        finish_job(&mut workspace);
        assert_eq!(
            fs::read(&a).unwrap(),
            b"new",
            "a reviewed name now holds other bytes"
        );
        assert_eq!(fs::read(&b).unwrap(), b"original");
        frame(&mut workspace);
        finish_job(&mut workspace);
        let revised = proposals(&workspace);
        assert_eq!(revised.actions[0].label, "Review Conflicts…");
        let rows = revised.details.unwrap();
        assert!(rows.contains("On disk · File · 3 B"), "{rows}");
        assert!(rows.contains("In archive · Plain text · 5 B"), "{rows}");
        assert!(
            rows.contains("Decide · a.txt") && rows.contains("Replace · b.txt"),
            "{rows}"
        );
        workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
        let list = conflicts(&mut workspace);
        assert_eq!(list.rows.len(), 1);
        assert_eq!(list.item(0).path, "a.txt");
        list.set(0, ConflictChoice::Skip);
        workspace.apply_conflict_step(ConflictStep::Extract, &context);
        finish_job(&mut workspace);
        workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
        finish_job(&mut workspace);
        assert_eq!(fs::read(&a).unwrap(), b"new");
        assert_eq!(fs::read(&b).unwrap(), b"second");
    }
}

#[test]
fn macos_the_held_solid_review_logs_only_written_names() {
    let mut fixture = Fixture::new(b"unused.txt");
    let (big, out) = solid_rar_with_member(&mut fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    workspace.apple_double_policy = AppleDoublePolicy::Always(AppleDoubleChoice::Skip);
    workspace.set_native_extraction_form_attached(true);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction.placement_chosen = true;
    workspace.extraction_defaults.files = ConflictChoice::KeepBoth;
    let serial = workspace.native_extraction_form().unwrap().serial;
    workspace.answer_native_extraction_form(serial, ExtractionFormAction::ShowAll, &context);
    until_held(&mut workspace);
    assert!(workspace.activity.entries().is_empty());
    assert_eq!(proposals(&workspace).actions[0].label, "Extract");
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    let new_file = out.join("Notes/a 2.txt");
    assert_eq!(fs::read(&new_file).unwrap(), big);
    assert_eq!(fs::read(out.join("Notes/a.txt")).unwrap(), b"old");
    let entries = workspace.activity.entries();
    assert_eq!(entries.len(), 1);
    let entry = &entries[0].1;
    assert!(!entry.report.lines().any(|text| text == "Extracted Notes"));
    let retained = entry.retained.as_ref().unwrap();
    // Despite its name, this member holds ordinary bytes, not AppleDouble.
    let other = out.join("__MACOSX/Notes/._a.txt");
    assert_eq!(fs::read(&other).unwrap(), b"just a file");
    let selected = retained.files(&out).unwrap();
    assert_eq!(selected.len(), 2);
    assert!(selected.contains(&new_file) && selected.contains(&other));
}

#[test]
fn macos_show_all_back_parks_the_background_plan_until_cancel_or_extract() {
    use arcforge_core::jobs::JobState;
    for cancel in [false, true] {
        let context = egui::Context::default();
        let mut fixture = archive(&[(b"one.txt", b"new")]);
        let source = fixture.directory.join("Survey.zip");
        fs::rename(&fixture.path, &source).unwrap();
        fixture.path = source;
        let out = folder(&fixture);
        let mut workspace = open(&fixture);
        workspace.set_native_extraction_form_attached(true);
        workspace.set_native_extraction_conflicts_attached(true);
        workspace.set_native_extraction_progress_attached(true);
        workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
        let serial = workspace.native_extraction_form().unwrap().serial;
        workspace.answer_native_extraction_form(serial, ExtractionFormAction::ShowAll, &context);
        finish_job(&mut workspace);
        assert!(
            proposals(&workspace)
                .details
                .unwrap()
                .starts_with("Destination\n")
        );
        let tasks = hold_jobs(&mut workspace);
        workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
        let write = tasks.try_recv().unwrap();
        let id = tasks.job(write.ticket);
        let serial = workspace.native_extraction_progress().unwrap().serial;
        workspace.background_native_extraction_progress(serial, &context);
        fs::write(out.join("one.txt"), b"other").unwrap();
        tasks.run(&write, &context);
        workspace.poll();
        let other = archive(&[(b"another.txt", b"other")]);
        workspace.open(other.path.clone(), &context);
        finish_job(&mut workspace);
        workspace.review_background_extraction(id, &context);
        let check = tasks.try_recv().unwrap();
        tasks.run(&check, &context);
        workspace.poll();
        let first = proposals(&workspace);
        let owner = "Extract from “Survey.zip”";
        let paths = first.details.as_deref().unwrap();
        assert!(
            paths.starts_with(&format!("{owner}\nDestination\n")),
            "{paths}"
        );
        assert!(!paths.contains("fixture.zip"));
        workspace.answer_extraction_metadata(NativeAlertAnswer::Action(1), &context);
        assert_eq!(
            workspace.operations.state(id),
            Some(JobState::WaitingForInput)
        );
        assert!(!workspace.extraction.open);
        workspace.review_background_extraction(id, &context);
        assert_eq!(proposals(&workspace).details, first.details);
        workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
        let question = workspace.native_extraction_conflicts().unwrap();
        assert!(question.notice.starts_with(owner), "{}", question.notice);
        assert!(question.notice.contains("Nothing has been written yet."));
        assert_eq!(question.destination, out.to_str().unwrap());
        conflicts(&mut workspace).set(0, ConflictChoice::KeepBoth);
        workspace.apply_conflict_step(ConflictStep::Extract, &context);
        let recheck = tasks.try_recv().unwrap();
        tasks.run(&recheck, &context);
        workspace.poll();
        assert!(proposals(&workspace).details.unwrap().starts_with(owner));
        assert_eq!(proposals(&workspace).actions[0].label, "Extract");
        workspace.answer_extraction_metadata(
            if cancel {
                NativeAlertAnswer::Cancel
            } else {
                NativeAlertAnswer::Action(0)
            },
            &context,
        );
        if !cancel {
            let last = tasks.try_recv().unwrap();
            assert_eq!(tasks.job(last.ticket), id);
            tasks.run(&last, &context);
        }
        workspace.poll();
        assert_eq!(fs::read(out.join("one.txt")).unwrap(), b"other");
        assert_eq!(out.join("one 2.txt").exists(), !cancel);
        assert_eq!(
            workspace.document.as_ref().unwrap().snapshot.path(),
            other.path
        );
        assert!(workspace.operations.is_idle());
    }
}

#[test]
fn macos_show_all_after_a_metadata_choice_keeps_reviewing_late_conflicts() {
    let context = egui::Context::default();
    let fixture = archive(&[(b"one.txt", b"new")]);
    let out = folder(&fixture);
    let mut workspace = open(&fixture);
    workspace.set_native_extraction_form_attached(true);
    workspace.set_native_extraction_conflicts_attached(true);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    workspace.answer_native_extraction_form(serial, ExtractionFormAction::Options(true), &context);
    workspace.answer_native_extraction_form(serial, ExtractionFormAction::ShowAll, &context);
    finish_job(&mut workspace);
    assert_eq!(proposals(&workspace).actions[0].label, "Continue…");
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    assert_eq!(proposals(&workspace).actions[1].label, "Review Metadata…");
    fs::write(out.join("one.txt"), b"later").unwrap();
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    frame(&mut workspace);
    finish_job(&mut workspace);
    assert_eq!(proposals(&workspace).actions[0].label, "Review Conflicts…");
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    conflicts(&mut workspace).set(0, ConflictChoice::KeepBoth);
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    finish_job(&mut workspace);
    let last = proposals(&workspace);
    assert_eq!(last.actions[0].label, "Extract");
    assert!(last.details.unwrap().contains("one 2.txt"));
    workspace.answer_extraction_metadata(NativeAlertAnswer::Cancel, &context);
    assert_eq!(fs::read(out.join("one.txt")).unwrap(), b"later");
    assert!(!out.join("one 2.txt").exists());
}

#[test]
fn macos_flat_review_pairs_each_duplicate_with_its_source_before_extracting() {
    use ExtractionFormAction as Action;
    let context = egui::Context::default();
    let fixture = archive(&[
        (b"North/View.png", b"north"),
        (b"South/View.png", b"south"),
        (b"What's new?.txt", b"update"),
    ]);
    let mut workspace = open(&fixture);
    workspace.set_native_extraction_form_attached(true);
    let out = folder(&fixture);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    for action in [
        Action::Options(true),
        Action::NewFolder(true),
        Action::FolderName("Prints".into()),
        Action::Flatten(true),
        Action::ShowAll,
    ] {
        workspace.answer_native_extraction_form(serial, action, &context);
    }
    finish_job(&mut workspace);
    let list = proposals(&workspace).details.unwrap();
    for row in [
        "Create · View.png  (entry 1)\n    From archive · North/View.png",
        "Create · View (1).png  (entry 2)\n    From archive · South/View.png",
        "Create · What's new?.txt  (entry 3)",
    ] {
        assert!(list.contains(row), "{list}");
    }
    assert!(names(&out).is_empty());
    assert_eq!(proposals(&workspace).actions[0].label, "Continue…");
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    assert_eq!(proposals(&workspace).actions[0].label, "Extract");
    assert!(names(&out).is_empty());
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert_eq!(report(&workspace).status, ExtractionStatus::Completed);
    let destination = out.join("Prints");
    assert_eq!(
        names(&destination),
        ["View (1).png", "View.png", "What's new?.txt"]
    );
    assert_eq!(fs::read(destination.join("View.png")).unwrap(), b"north");
    assert_eq!(
        fs::read(destination.join("View (1).png")).unwrap(),
        b"south"
    );
    assert_eq!(
        fs::read(destination.join("What's new?.txt")).unwrap(),
        b"update"
    );
}

#[test]
fn macos_back_from_flat_outputs_drops_the_old_folder_and_duplicate_mapping() {
    use ExtractionFormAction as Action;
    let context = egui::Context::default();
    let fixture = archive(&[(b"North/View.png", b"north"), (b"South/View.png", b"south")]);
    let original = fs::read(&fixture.path).unwrap();
    let mut workspace = open(&fixture);
    workspace.set_native_extraction_form_attached(true);
    let out = folder(&fixture);
    let second = fixture.directory.join("second");
    fs::create_dir(&second).unwrap();
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    for action in [
        Action::Options(true),
        Action::NewFolder(true),
        Action::FolderName("Prints".into()),
        Action::Flatten(true),
        Action::ShowAll,
    ] {
        workspace.answer_native_extraction_form(serial, action, &context);
    }
    finish_job(&mut workspace);
    assert!(
        proposals(&workspace)
            .details
            .unwrap()
            .contains("View (1).png")
    );
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(1), &context);
    assert!(workspace.extraction.request.is_none());
    let serial = workspace.native_extraction_form().unwrap().serial;
    workspace.answer_native_extraction_form(serial, Action::ChooseParent, &context);
    assert!(matches!(
        workspace.native_picker_request.take(),
        Some(NativePickerPurpose::ExtractionParent {
            keep_name: true,
            ..
        })
    ));
    workspace.review_extraction_parent(ExtractionScope::All, second.clone(), true);
    let serial = workspace.native_extraction_form().unwrap().serial;
    workspace.answer_native_extraction_form(serial, Action::Flatten(false), &context);
    workspace.answer_native_extraction_form(serial, Action::ShowAll, &context);
    finish_job(&mut workspace);
    let list = proposals(&workspace).details.unwrap();
    assert!(
        list.contains("/second/Prints\n") && !list.contains("View (1).png"),
        "{list}"
    );
    for name in ["North/View.png", "South/View.png"] {
        assert!(list.contains(&format!("Create · {name}")), "{list}");
    }
    workspace.answer_extraction_metadata(NativeAlertAnswer::Cancel, &context);
    assert!(names(&out).is_empty() && names(&second).is_empty());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn macos_show_all_previews_the_resolved_choices_and_returns_without_writing() {
    let context = egui::Context::default();
    let (_fixture, root, mut workspace) = field_notes(&context);
    workspace.select_row_key(&RowKey::Entry(2), egui::Modifiers::SHIFT, &context);
    finish_job(&mut workspace);
    let out = root.join("Projects");
    workspace.set_native_extraction_form_attached(true);
    workspace.set_native_extraction_conflicts_attached(true);
    workspace.review_extraction_parent(ExtractionScope::Selected, out, false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    workspace.answer_native_extraction_form(serial, ExtractionFormAction::ShowAll, &context);
    assert!(workspace.extraction.checking);
    finish_job(&mut workspace);
    let first = proposals(&workspace);
    assert_eq!(first.actions[0].label, "Review Conflicts…");
    let list = first.details.unwrap();
    for row in [
        "Merge folder · Illustrations",
        "Decide · Illustrations/Alpine lake.png",
        "Decide · Illustrations/Blue hour.png",
        "Create · Illustrations/First light.png",
    ] {
        assert!(list.contains(row), "{list}");
    }
    check(&root, "before");
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    let list = conflicts(&mut workspace);
    for row in 0..list.rows.len() {
        let choice = if list.item(row).path.ends_with("Alpine lake.png") {
            ConflictChoice::KeepBoth
        } else {
            ConflictChoice::KeepNewer
        };
        list.set(row, choice);
    }
    assert_eq!(
        workspace.native_extraction_conflicts().unwrap().action,
        "Review Outputs…"
    );
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    finish_job(&mut workspace);
    let ready = proposals(&workspace);
    assert_eq!(ready.actions[0].label, "Extract");
    let rows = ready.details.unwrap();
    assert!(
        rows.contains("Keep both · Illustrations/Alpine lake 2.png"),
        "{rows}"
    );
    assert!(
        rows.contains("Replace · Illustrations/Blue hour.png"),
        "{rows}"
    );
    assert_eq!(ready.actions[1].label, "Back");
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(1), &context);
    check(&root, "before");
    assert!(workspace.extraction.request.is_none());
    assert_eq!(workspace.selected_entries, BTreeSet::from([0, 1, 2]));
    let serial = workspace.native_extraction_form().unwrap().serial;
    workspace.answer_native_extraction_form(serial, ExtractionFormAction::ShowAll, &context);
    finish_job(&mut workspace);
    assert_eq!(proposals(&workspace).actions[0].label, "Review Conflicts…");
    workspace.answer_extraction_metadata(NativeAlertAnswer::Cancel, &context);
    check(&root, "before");
}

#[test]
fn macos_show_all_pages_through_the_whole_wrapper_without_writing() {
    let context = egui::Context::default();
    let names = (0..137)
        .map(|i| format!("name{i:03}.txt"))
        .collect::<Vec<_>>();
    let fixture = archive(
        &names
            .iter()
            .map(|name| (name.as_bytes(), b"text".as_slice()))
            .collect::<Vec<_>>(),
    );
    let mut workspace = open(&fixture);
    workspace.set_native_extraction_form_attached(true);
    workspace.review_extraction_parent(ExtractionScope::All, folder(&fixture), false);
    let target = workspace.extraction.target();
    let serial = workspace.native_extraction_form().unwrap().serial;
    workspace.answer_native_extraction_form(serial, ExtractionFormAction::ShowAll, &context);
    finish_job(&mut workspace);
    let first = proposals(&workspace);
    assert_eq!(first.actions[2].label, "Next Page");
    let rows = first.details.as_deref().unwrap();
    assert!(rows.contains("Create · name000.txt"));
    assert!(!rows.contains("name136.txt"));
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(2), &context);
    let last = proposals(&workspace);
    assert!(last.details.unwrap().contains("Create · name136.txt"));
    assert!(!target.exists());
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert_eq!(fs::read_dir(&target).unwrap().count(), 137);
}

fn check(root: &std::path::Path, state: &str) {
    let output = Command::new("python3")
        .args([
            "-B",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../scripts/macos_workspace.py"
            ),
            state,
        ])
        .arg(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{state}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn field_notes(context: &egui::Context) -> (Fixture, PathBuf, ArchiveWorkspace) {
    let mut fixture = Fixture::new(b"unused.txt");
    let root = fixture.directory.join("examples");
    check(&root, "prepare");
    fixture.path = root.join("Field notes.zip");
    let mut workspace = opened_workspace(&fixture, context);
    workspace.set_view(ViewMode::Outline, context);
    finish_job(&mut workspace);
    workspace.toggle_folder("Illustrations/".into(), context);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, context);
    finish_job(&mut workspace);
    assert!(workspace.preview.as_ref().unwrap().image.is_some());
    (fixture, root, workspace)
}

fn review_illustrations(
    workspace: &mut ArchiveWorkspace,
    out: &std::path::Path,
    context: &egui::Context,
) {
    workspace.select_row_key(&RowKey::Entry(2), egui::Modifiers::SHIFT, context);
    finish_job(workspace);
    assert_eq!(workspace.selected_entries, BTreeSet::from([0, 1, 2]));
    workspace.set_native_extraction_progress_attached(true);
    workspace.set_native_extraction_conflicts_attached(true);
    workspace.review_extraction_parent(ExtractionScope::Selected, out.to_path_buf(), false);
    extract(workspace, context);
    let list = conflicts(workspace);
    assert_eq!(list.rows.len(), 2);
    for row in 0..2 {
        let choice = match list.item(row).path.as_str() {
            "Illustrations/Alpine lake.png" => ConflictChoice::KeepBoth,
            "Illustrations/Blue hour.png" => ConflictChoice::KeepNewer,
            path => panic!("Unexpected conflict {path}"),
        };
        list.set(row, choice);
    }
}

fn low_space() -> ArchiveError {
    const MIB: u64 = 1 << 20;
    ArchiveError::InsufficientSpace {
        needed: Some(101 * MIB / 10),
        available: 254 * MIB,
        reserve: 256 * MIB,
    }
}

#[test]
fn macos_shortage_before_writing_reopens_the_folder_panel_with_the_selected_draft() {
    use crate::tests::temporary_copies::script_alerts;
    use ExtractionFormAction as Action;

    for (cancel, filtered) in [(true, false), (false, false), (false, true)] {
        let context = egui::Context::default();
        let (_fixture, root, mut workspace) = field_notes(&context);
        workspace.select_row_key(&RowKey::Entry(2), egui::Modifiers::SHIFT, &context);
        finish_job(&mut workspace);
        let original = root.join("Projects");
        let alternative = root.join("Another disk");
        fs::create_dir(&alternative).unwrap();
        workspace.set_native_extraction_form_attached(true);
        workspace.review_extraction_parent(ExtractionScope::Selected, original.clone(), false);
        let serial = workspace.native_extraction_form().unwrap().serial;
        for action in [
            Action::Options(true),
            Action::NewFolder(true),
            Action::FolderName("Keep these".into()),
            Action::Flatten(true),
        ] {
            workspace.answer_native_extraction_form(serial, action, &context);
        }
        if filtered {
            for action in [
                Action::EditFilter,
                Action::Exclude("First light.png".into()),
            ] {
                workspace.answer_native_extraction_form(serial, action, &context);
            }
            wait_for_filter(&mut workspace, &context, "2 to extract");
            workspace.answer_native_extraction_form(serial, Action::ApplyFilter, &context);
        }
        let jobs = hold_jobs(&mut workspace);
        start_default_extraction(&mut workspace, &context);
        let write = jobs.try_recv().unwrap();
        if filtered {
            assert!(
                crate::edition::check(arcforge_core::BuildVariant::Free.into(), &write.task)
                    .is_err()
            );
        }
        jobs.send(Reply {
            ticket: write.ticket,
            result: Err(low_space()),
        });
        workspace.poll();
        let answer = if cancel {
            NativeAlertAnswer::Cancel
        } else {
            NativeAlertAnswer::Action(0)
        };
        let asked = script_alerts(&mut workspace, &[answer]);
        workspace.service_extraction_report(&NoNativeParent, &context);
        let alert = &asked.lock().unwrap()[0];
        assert_eq!(alert.actions[0].label, "Choose Another Folder…");
        assert_eq!(alert.dismiss.label(), "Cancel");
        for fragment in ["254 MiB", "256 MiB", "10.1 MiB", "Keep these"] {
            assert!(alert.detail.contains(fragment), "{}", alert.detail);
        }
        assert!(!alert.detail.contains("Filename interpretation"));
        assert_eq!(workspace.selected_entries, BTreeSet::from([0, 1, 2]));
        assert!(!original.join("Keep these").exists());
        if cancel {
            assert!(!workspace.extraction.open && !workspace.native_picker_pending());
            check(&root, "before");
            continue;
        }
        let purpose = workspace.native_picker_request.take().unwrap();
        assert!(matches!(
            purpose,
            NativePickerPurpose::ExtractionParent {
                scope: ExtractionScope::Selected,
                keep_name: true
            }
        ));
        let (mut picker, result) = controlled_picker(workspace.generation, &context);
        picker.purpose = purpose;
        workspace.native_picker = Some(picker);
        result.send(Some(alternative.clone())).unwrap();
        workspace.poll_native_picker(&context);
        let view = workspace.native_extraction_form().unwrap();
        assert_ne!(view.serial, serial);
        assert!(view.expanded && view.new_folder && !view.all);
        assert_eq!(view.selected, 3);
        assert!(workspace.extraction_defaults.flatten);
        assert_eq!(view.folder_name, "Keep these");
        assert_eq!(view.filter_active, filtered);
        let target = alternative.join("Keep these");
        assert_eq!(workspace.extraction.target(), target);
        assert!(workspace.extraction.request.is_none());
        assert!(jobs.try_recv().is_err() && !target.exists());
        start_default_extraction(&mut workspace, &context);
        jobs.run(&jobs.try_recv().unwrap(), &context);
        workspace.poll();
        assert!(report(&workspace).is_complete());
        assert_eq!(
            fs::read_dir(&target).unwrap().count(),
            if filtered { 2 } else { 3 }
        );
        assert_eq!(target.join("First light.png").is_file(), !filtered);
        for name in ["Alpine lake.png", "Blue hour.png"] {
            assert!(target.join(name).is_file());
        }
        check(&root, "before");
    }
}

#[test]
fn macos_folder_retry_never_redirects_retained_output_or_another_selection() {
    use crate::tests::temporary_copies::script_alerts;
    enum Case {
        Retained,
        SourceRead,
        NameTaken,
        OtherSelection,
        OtherDocument,
        PanelCanceled,
    }
    for case in [
        Case::Retained,
        Case::SourceRead,
        Case::NameTaken,
        Case::OtherSelection,
        Case::OtherDocument,
        Case::PanelCanceled,
    ] {
        let context = egui::Context::default();
        let fixture = archive(&[(b"one.txt", b"one"), (b"two.txt", b"two")]);
        let mut workspace = open(&fixture);
        workspace.selected_entries.insert(0);
        let destination = folder(&fixture);
        let scope = if matches!(case, Case::PanelCanceled) {
            ExtractionScope::All
        } else {
            ExtractionScope::Selected
        };
        workspace.review_extraction_parent(scope, destination.clone(), false);
        let (stalled, response) = std::sync::mpsc::channel();
        if matches!(case, Case::PanelCanceled) {
            workspace.set_native_extraction_form_attached(true);
            workspace.extraction.expanded = true;
            workspace.extraction.space = crate::extraction_space::Disclosure::Reading {
                response,
                deadline: std::time::Instant::now() + std::time::Duration::from_secs(60),
            };
        }
        let jobs = hold_jobs(&mut workspace);
        start_default_extraction(&mut workspace, &context);
        let request = jobs.try_recv().unwrap();
        let result = match case {
            Case::Retained => {
                let mut partial = extraction_report(ExtractionStatus::Failed);
                partial.error = Some(ArchiveError::InsufficientSpace {
                    needed: None,
                    available: 12,
                    reserve: 256 << 20,
                });
                Ok(Completed::Extraction(Box::new(partial)))
            }
            Case::PanelCanceled => Err(ArchiveError::FolderNotGranted {
                folder: native_path::display(&destination),
                native: Box::new(destination.clone()),
            }),
            Case::SourceRead => Err(ArchiveError::Io("Permission denied".into())),
            Case::NameTaken => Err(ArchiveError::DestinationExists("Pictures".into())),
            _ => Err(low_space()),
        };
        jobs.send(Reply {
            ticket: request.ticket,
            result,
        });
        workspace.poll();
        match case {
            Case::OtherSelection => workspace.selected_entries = BTreeSet::from([1]),
            Case::OtherDocument => workspace.document = Some(fixture.document()),
            _ => {}
        }
        let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
        workspace.service_extraction_report(&NoNativeParent, &context);
        let action = &asked.lock().unwrap()[0].actions[0].label;
        match case {
            Case::Retained => assert_eq!(action, "Copy Destination"),
            Case::SourceRead | Case::NameTaken => assert_eq!(action, "Edit Destination"),
            _ => assert_eq!(action, "Choose Another Folder…"),
        }
        if matches!(case, Case::PanelCanceled) {
            let (mut picker, result) = controlled_picker(workspace.generation, &context);
            picker.purpose = workspace.native_picker_request.take().unwrap();
            workspace.native_picker = Some(picker);
            result.send(None).unwrap();
            workspace.poll_native_picker(&context);
            assert!(
                workspace.extraction.open
                    && matches!(workspace.extraction.state, ExtractionState::Editing)
            );
            assert!(workspace.extraction.request.is_none());
            assert_eq!(workspace.extraction.parent(), destination);
            assert!(stalled.send(None).is_err());
            assert!(workspace.native_extraction_form().unwrap().show_limits);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                workspace.poll_background(&context);
                let limits = workspace.native_extraction_form().unwrap().limits;
                if limits.contains("Reserve") {
                    break;
                }
                assert!(std::time::Instant::now() < deadline, "{limits}");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        assert!(jobs.try_recv().is_err() && !workspace.native_picker_pending());
        assert_eq!(fs::read_dir(destination).unwrap().count(), 0);
    }
}

#[test]
fn macos_extraction_never_puts_encrypted_names_in_progress_or_activity() {
    let context = egui::Context::default();
    let source = crate::tests::passwords::rar_copy("rar50/header_encrypted.rar", "Locked.rar");
    let mut workspace = ArchiveWorkspace::default();
    crate::tests::passwords::prompt_answers(&mut workspace, &[Some("password")]);
    workspace.open(source.path.clone(), &context);
    crate::tests::passwords::settle(&mut workspace, &context);
    let document = workspace.document.as_ref().unwrap();
    assert!(document.source.names_encrypted());
    let member = document
        .snapshot
        .entries
        .iter()
        .find(|entry| !entry.is_directory)
        .unwrap();
    let id = member.id;
    let name = member.name.shown();
    let held = hold_jobs(&mut workspace);
    workspace.set_native_extraction_progress_attached(true);
    choose_extraction_parent(&mut workspace, ExtractionScope::All);
    start_default_extraction(&mut workspace, &context);
    let request = held.try_recv().unwrap();
    let queue = workspace.operations.queue.as_ref().unwrap();
    queue.report(
        held.job(request.ticket),
        jobs::JobProgress::Extraction(ExtractionProgress {
            phase: ExtractionPhase::Extracting,
            current_entry: Some(id),
            completed_entries: 0,
            total_entries: 1,
            bytes_written: 32,
            total_bytes: 0,
        }),
    );
    workspace.poll();
    let progress = workspace.native_extraction_progress().unwrap();
    let row = &workspace.operations.rows()[0];
    assert!(
        progress.item.is_none() && !row.progress.contains(&name),
        "protected name visible on sheet = {}, in Activity = {}",
        progress.item.is_some(),
        row.progress.contains(&name)
    );
    assert!(progress.counts.unwrap().contains("32 B"));
    assert!(progress.fraction.is_none());
}

#[test]
fn macos_field_notes_background_decision_preserves_the_foreground_document() {
    use arcforge_core::jobs::JobState;
    for cancel in [true, false] {
        let context = egui::Context::default();
        let (_fixture, root, mut workspace) = field_notes(&context);
        let out = root.join("Projects");
        review_illustrations(&mut workspace, &out, &context);
        check(&root, "before");
        let jobs = hold_jobs(&mut workspace);
        workspace.apply_conflict_step(ConflictStep::Extract, &context);
        let write = jobs.try_recv().unwrap();
        let id = jobs.job(write.ticket);
        let serial = workspace.native_extraction_progress().unwrap().serial;
        workspace.background_native_extraction_progress(serial, &context);
        fs::create_dir(out.join("Illustrations/First light.png")).unwrap();
        jobs.run(&write, &context);
        workspace.poll();
        assert_eq!(
            workspace.operations.state(id),
            Some(JobState::WaitingForInput)
        );
        let other = root.join("Delivery.zip");
        workspace.open(other.clone(), &context);
        finish_job(&mut workspace);
        // Delivery has a different physical record with the same numeric ID.
        workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
        finish_job(&mut workspace);
        let foreground = workspace.document.clone().unwrap();
        assert_eq!(foreground.snapshot.path(), other);
        assert_eq!(workspace.selected, Some(0));
        let row = &workspace.operations.rows()[0];
        assert_eq!(row.archive, "Field notes.zip");
        assert!(
            row.title.contains(&native_path::display(&out)),
            "Missing extraction destination"
        );
        if cancel {
            workspace.cancel_operation(id);
            workspace.poll();
            check(&root, "canceled");
        } else {
            workspace.review_background_extraction(id, &context);
            let recheck = jobs.try_recv().unwrap();
            assert_eq!(jobs.job(recheck.ticket), id);
            workspace.operations.queue.as_ref().unwrap().report(
                id,
                jobs::JobProgress::Extraction(ExtractionProgress {
                    phase: ExtractionPhase::Checking,
                    current_entry: Some(0),
                    completed_entries: 0,
                    total_entries: 3,
                    bytes_written: 0,
                    total_bytes: 0,
                }),
            );
            workspace.poll();
            let progress = workspace.native_extraction_progress().unwrap();
            assert_eq!(
                progress.item.as_deref(),
                Some("Illustrations/Alpine lake.png")
            );
            assert!(progress.destination.ends_with("Projects"));
            jobs.run(&recheck, &context);
            workspace.poll();
            let review = workspace.native_extraction_conflicts().unwrap();
            assert_eq!(review.rows.count, 1);
            assert_eq!(
                review.rows.row(0).unwrap().path,
                "Illustrations/First light.png"
            );
            for action in [
                ExtractionConflictAction::Choose {
                    row: 0,
                    choice: ConflictChoice::KeepBoth,
                },
                ExtractionConflictAction::Continue,
            ] {
                workspace.answer_native_extraction_conflict(review.rows.serial, action, &context);
            }
            let resumed = jobs.try_recv().unwrap();
            assert_eq!(jobs.job(resumed.ticket), id);
            jobs.run(&resumed, &context);
            workspace.poll();
            check(&root, "completed");
            let entries = workspace.activity.entries();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].1.destination.as_deref(), Some(out.as_path()));
            let retained = entries[0].1.retained.as_ref().unwrap();
            let names = ["Alpine lake 2.png", "Blue hour.png", "First light 2.png"];
            assert_eq!(
                retained.files(&out).unwrap(),
                names.map(|name| out.join("Illustrations").join(name))
            );
            assert!(
                entries[0].1.report.contains("First light 2.png"),
                "{}",
                entries[0].1.report
            );
        }
        assert!(workspace.operations.is_idle());
        assert!(Arc::ptr_eq(
            &foreground,
            workspace.document.as_ref().unwrap()
        ));
        assert_eq!(workspace.selected_entries, BTreeSet::from([0]));
    }
}

#[test]
fn macos_field_notes_changed_source_and_reviewed_save_as() {
    let context = egui::Context::default();
    let (fixture, root, mut workspace) = field_notes(&context);
    // The shared save replay also checks that the damaged neighbor is untouched.
    check(&root, "prepare-damage");
    let initial = fs::read(&fixture.path).unwrap();
    workspace.dispatch_command(WorkspaceCommand::RenameSelected, &context);
    workspace.inline_rename.as_mut().unwrap().text = "Braies.png".into();
    workspace.finish_inline_rename(&context, true);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    assert!(workspace.applied_show_changes);
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits());
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    finish_job(&mut workspace);
    assert!(workspace.has_staged_edits());
    // Simulate another editor. Keep that revision through both attempted
    // writes and don't let a different document inherit the rename.
    let other = Command::new("python3")
        .args(["-I", "-c", "import sys,zipfile\nwith zipfile.ZipFile(sys.argv[1],'a') as z: z.writestr('Concurrent.txt',b'Keep my work.\\n')"])
        .arg(&fixture.path).status().unwrap();
    assert!(other.success());
    let changed = fs::read(&fixture.path).unwrap();
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    assert!(workspace.source_changed && workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), changed);
    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    finish_job(&mut workspace);
    assert_eq!(
        asked(&workspace),
        Some((
            Transition::Revert,
            Prompt::Revert {
                source_changed: true
            }
        ))
    );
    workspace.answer_transition(Decision::Cancel, &context);
    assert!(workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), changed);

    // Supply the original bytes again, just as a user could restore a
    // backup. Only after revalidation can the app offer Save As.
    let concurrent = root.join("Newer.zip");
    fs::rename(&fixture.path, &concurrent).unwrap();
    fs::write(&fixture.path, &initial).unwrap();
    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().can_save_as && workspace.has_staged_edits());
    let output = root.join("Revised.zip");
    fs::write(&output, b"previous file").unwrap();
    workspace.start_save_as(output.clone(), &context);
    wait_for_save_review(&mut workspace);
    assert_eq!(fs::read(&output).unwrap(), b"previous file");
    workspace.answer_save_review(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.document.as_ref().unwrap().snapshot.path(), output);
    assert!(!workspace.has_staged_edits() && !workspace.toolbar_state().can_undo);
    assert_eq!(fs::read(&fixture.path).unwrap(), initial);
    assert_eq!(fs::read(&concurrent).unwrap(), changed);
    fs::rename(&concurrent, &fixture.path).unwrap();
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(matches!(
        workspace.test_verdict(0),
        Some(arcforge_core::archive::EntryVerdict::Verified { .. })
    ));
    check(&root, "saved");
}

#[test]
fn macos_foreground_access_loss_offers_a_new_folder_without_reusing_decisions() {
    use crate::tests::temporary_copies::script_alerts;
    use ExtractionFormAction as Action;
    use std::os::unix::fs::PermissionsExt as _;

    // None moves the folder. Permission bits distinguish a lost read
    // grant from a parent that can still be opened but no longer written.
    for (mode, wrapped) in [
        (None, false),
        (Some(0o000), false),
        (Some(0o000), true),
        (None, true),
        (Some(0o555), true),
    ] {
        let context = egui::Context::default();
        let (_fixture, root, mut workspace) = field_notes(&context);
        let out = root.join("Projects");
        let moved = root.join("Former Projects");
        if wrapped {
            workspace.select_row_key(&RowKey::Entry(2), egui::Modifiers::SHIFT, &context);
            finish_job(&mut workspace);
            workspace.set_native_extraction_form_attached(true);
            workspace.review_extraction_parent(ExtractionScope::Selected, out.clone(), false);
            let serial = workspace.native_extraction_form().unwrap().serial;
            for action in [
                Action::Options(true),
                Action::NewFolder(true),
                Action::FolderName("Pictures".into()),
            ] {
                workspace.answer_native_extraction_form(serial, action, &context);
            }
            assert_eq!(workspace.extraction.target(), out.join("Pictures"));
        } else {
            review_illustrations(&mut workspace, &out, &context);
        }
        let jobs = hold_jobs(&mut workspace);
        if wrapped {
            start_default_extraction(&mut workspace, &context);
        } else {
            workspace.apply_conflict_step(ConflictStep::Extract, &context);
        }
        let write = jobs.try_recv().unwrap();
        let permissions = out.metadata().unwrap().permissions();
        if let Some(bits) = mode {
            fs::set_permissions(&out, fs::Permissions::from_mode(bits)).unwrap();
        } else {
            fs::rename(&out, &moved).unwrap();
        }
        jobs.run(&write, &context);
        if mode.is_some() {
            fs::set_permissions(&out, permissions).unwrap();
        } else {
            assert!(!out.exists());
            fs::rename(&moved, &out).unwrap();
        }
        workspace.poll();
        let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
        workspace.service_extraction_report(&NoNativeParent, &context);
        let alert = &asked.lock().unwrap()[0];
        assert_eq!(
            alert.actions[0].label, "Choose Another Folder…",
            "mode={mode:?}, wrapped={wrapped}: {}",
            alert.detail
        );
        assert_eq!(alert.dismiss.label(), "Cancel");
        assert!(matches!(
            workspace.native_picker_request,
            Some(NativePickerPurpose::ExtractionParent {
                scope: ExtractionScope::Selected,
                keep_name: true,
            })
        ));
        assert!(workspace.extraction.request.is_none());
        assert_eq!(workspace.selected_entries, BTreeSet::from([0, 1, 2]));
        assert!(jobs.try_recv().is_err());
        check(&root, "before");
    }
}

/// D09, E06 and E08. Hold the job between the reviewed choices and the first write.
/// When Stop and completion cross, only the worker knows what survived.
#[test]
fn macos_field_notes_access_loss_and_stop_after_the_last_write() {
    use arcforge_core::activity::ActivityOutcome;
    use std::os::unix::fs::PermissionsExt as _;

    enum Change {
        Moved,
        Denied,
        LateStop,
    }

    for change in [Change::Moved, Change::Denied, Change::LateStop] {
        let context = egui::Context::default();
        let (_fixture, root, mut workspace) = field_notes(&context);
        let out = root.join("Projects");
        let moved = root.join("Former Projects");
        review_illustrations(&mut workspace, &out, &context);
        let jobs = hold_jobs(&mut workspace);
        workspace.apply_conflict_step(ConflictStep::Extract, &context);
        let write = jobs.try_recv().unwrap();
        let id = jobs.job(write.ticket);
        let serial = workspace.native_extraction_progress().unwrap().serial;
        workspace.background_native_extraction_progress(serial, &context);
        let original_mode = out.metadata().unwrap().permissions();
        match change {
            Change::Moved => fs::rename(&out, &moved).unwrap(),
            Change::Denied => fs::set_permissions(&out, fs::Permissions::from_mode(0o000)).unwrap(),
            Change::LateStop => {}
        }
        jobs.run(&write, &context);
        // Restore the test directory before asserting anything about the result.
        match change {
            Change::Moved => {
                assert!(!out.exists());
                fs::rename(&moved, &out).unwrap();
            }
            Change::Denied => fs::set_permissions(&out, original_mode).unwrap(),
            Change::LateStop => workspace.cancel_operation(id),
        }
        workspace.poll();
        assert!(workspace.operations.is_idle(), "{}", workspace.status);
        let entries = workspace.activity.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(workspace.selected_entries, BTreeSet::from([0, 1, 2]));
        match change {
            Change::LateStop => {
                assert_eq!(entries[0].1.outcome, ActivityOutcome::Completed);
                check(&root, "written");
            }
            Change::Denied | Change::Moved => {
                assert_eq!(entries[0].1.outcome, ActivityOutcome::Failed);
                assert!(workspace.error.is_some());
                check(&root, "before");
            }
        }
    }
}
