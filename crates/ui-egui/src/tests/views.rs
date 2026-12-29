//! What the views have in common (#51).

use super::*;

#[cfg(target_os = "macos")]
fn selected_child(context: &egui::Context) -> (Fixture, ArchiveWorkspace) {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"A/notes.txt", b"first"), (b"B/notes.txt", b"second")]),
    )
    .unwrap();
    let mut workspace = opened_workspace(&fixture, context);
    workspace.set_view(ViewMode::Outline, context);
    finish_job(&mut workspace);
    workspace.navigate(Some("A/".into()), context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::GoBack, context);
    finish_job(&mut workspace);
    workspace.toggle_folder("B/".into(), context);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::NONE, context);
    assert!(workspace.preview_is_loading(1));
    (fixture, workspace)
}

#[cfg(target_os = "macos")]
#[test]
fn macos_columns_resumes_an_interrupted_automatic_preview() {
    let context = egui::Context::default();
    let (_fixture, mut workspace) = selected_child(&context);
    workspace.set_view(ViewMode::Columns, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.applied_view_mode, ViewMode::Columns);
    assert_eq!(workspace.selected, Some(1));
    assert_eq!(
        workspace.preview.as_ref().map(|p| p.preview.entry_id),
        Some(1)
    );
    assert!(workspace.history.peek(false).is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_canceling_columns_keeps_forward_history() {
    let context = egui::Context::default();
    let (_fixture, mut workspace) = selected_child(&context);
    let history = workspace.history.clone();
    workspace.set_view(ViewMode::Columns, &context);
    workspace.cancel();
    finish_job(&mut workspace);
    assert_eq!(workspace.applied_view_mode, ViewMode::Outline);
    assert_eq!(workspace.history, history);
    workspace.dispatch_command(WorkspaceCommand::GoForward, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.folder.as_deref(), Some("A/"));
    assert!(workspace.preview.is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_only_the_last_view_can_resume_the_selected_entry() {
    let context = egui::Context::default();
    let (_fixture, mut workspace) = selected_child(&context);
    workspace.set_view(ViewMode::Columns, &context);
    workspace.set_view(ViewMode::List, &context);
    let last = workspace.request;
    finish_job(&mut workspace);
    assert_eq!(workspace.request, last + 1);
    assert_eq!(workspace.applied_view_mode, ViewMode::List);
    assert_eq!(workspace.folder, None);
    assert_eq!(workspace.history.peek(false), Some(&Some("A/".into())));
    assert_eq!(workspace.preview.as_ref().unwrap().preview.entry_id, 1);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_search_replacing_a_view_drops_its_interrupted_read() {
    let context = egui::Context::default();
    let (_fixture, mut workspace) = selected_child(&context);
    workspace.set_view(ViewMode::Columns, &context);
    workspace.query = "missing".into();
    workspace.filter(&context);
    let last = workspace.request;
    finish_job(&mut workspace);
    assert_eq!(workspace.request, last);
    assert!(workspace.rows.is_empty());
    assert_eq!(workspace.folder, None);
    assert_eq!(workspace.history.peek(false), Some(&Some("A/".into())));
    assert!(workspace.preview.is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_hidden_child_does_not_resume_a_preview() {
    let context = egui::Context::default();
    let (_fixture, mut workspace) = selected_child(&context);
    workspace.toggle_folder("B/".into(), &context);
    let last_filter = workspace.request;
    finish_job(&mut workspace);
    assert_eq!(workspace.request, last_filter);
    assert_eq!(workspace.selected, None);
    assert!(workspace.preview.is_none());
}

/// B02–B07 starts with a disclosure triangle, not navigation into a folder.
#[cfg(target_os = "macos")]
#[test]
fn macos_columns_keeps_the_selected_record_from_an_expanded_outline() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Illustrations/Same.txt", b"first"),
            (b"Illustrations/Same.txt", b"second"),
            (b"README.txt", b"root"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::Outline, &context);
    finish_job(&mut workspace);
    workspace.toggle_folder("Illustrations/".into(), &context);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.folder, None);
    workspace.inspector_tab = 1;
    for mode in [
        ViewMode::List,
        ViewMode::Columns,
        ViewMode::Icons,
        ViewMode::FlatList,
        ViewMode::Outline,
    ] {
        workspace.set_view(mode, &context);
        finish_job(&mut workspace);
        assert_eq!(workspace.selected_entries, BTreeSet::from([1]), "{mode:?}");
        assert_eq!(workspace.selected, Some(1), "{mode:?}");
        assert_eq!(workspace.inspector_tab, 1, "{mode:?}");
        assert_eq!(
            workspace.preview.as_ref().unwrap().preview.entry_id,
            1,
            "{mode:?}"
        );
        assert_eq!(
            workspace.native_archive_selection(),
            Some((1, Some("6 B".into())))
        );
        if mode == ViewMode::Columns {
            assert_eq!(workspace.folder.as_deref(), Some("Illustrations/"));
            assert!(
                workspace
                    .rows
                    .iter()
                    .any(|row| row.column == Some(0) && row.entry == Some(2))
            );
            assert!(
                workspace
                    .rows
                    .iter()
                    .any(|row| row.column == Some(1) && row.entry == Some(1))
            );
        }
    }
    workspace.dispatch_command(WorkspaceCommand::GoBack, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.folder, None);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_standalone_appledouble_has_a_visible_payload_without_revealing_hidden_zip_members() {
    let fixture = Fixture::new(b"unused.txt");
    let metadata = include_bytes!("../../../../tests/fixtures/mac-files/appledouble.ad");
    let path = fixture.directory.join("appledouble.ad");
    fs::write(&path, metadata).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .snapshot
            .capabilities()
            .format
            .id,
        "appledouble"
    );
    for mode in [
        ViewMode::Outline,
        ViewMode::Columns,
        ViewMode::Icons,
        ViewMode::List,
        ViewMode::FlatList,
    ] {
        workspace.set_view(mode, &context);
        finish_job(&mut workspace);
        assert_eq!(workspace.rows.len(), 1, "{mode:?}");
        assert_eq!(workspace.rows[0].entry, Some(0));
        assert!(!workspace.show_hidden_files);
    }
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"._appledouble", metadata)]),
    )
    .unwrap();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.rows.is_empty());
    workspace.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.rows.len(), 1);
    assert_eq!(workspace.rows[0].entry, Some(0));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_visibility_retires_hidden_rows_and_keeps_the_visible_selection() {
    let fixture = Fixture::new(b"unused.txt");
    let original = stored_zip_entries(&[
        (b".Private.txt", b"hidden"),
        (b"Public.txt", b"visible"),
        (b".Notes/Guide.txt", b"inside"),
        (b"__MACOSX/._Public.txt", b"sidecar"),
    ]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    for mode in [
        ViewMode::Outline,
        ViewMode::Columns,
        ViewMode::Icons,
        ViewMode::List,
        ViewMode::FlatList,
    ] {
        workspace.set_view(mode, &context);
        finish_job(&mut workspace);
        assert_eq!(workspace.rows.len(), 1, "{mode:?}");
        assert_eq!(workspace.rows[0].entry, Some(1));
        workspace.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, &context);
        finish_job(&mut workspace);
        assert!(workspace.rows.iter().any(|row| row.entry == Some(0)));
        workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
        finish_job(&mut workspace);
        assert_eq!(workspace.preview.as_ref().unwrap().preview.entry_id, 0);
        workspace.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, &context);
        finish_job(&mut workspace);
        assert_eq!(workspace.selection_count(), 0, "{mode:?}");
        assert_eq!(workspace.selected, None);
        assert!(workspace.preview.is_none());
        assert!(!workspace.toolbar_state().can_delete);
    }

    workspace.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, &context);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.selected_entries, BTreeSet::from([1]));
    assert_eq!(workspace.preview.as_ref().unwrap().preview.entry_id, 1);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.entries.len(),
        4
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_hiding_a_folder_skips_its_history_step_without_losing_visible_steps() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b".Private/Notes.txt", b"private"),
            (b"Public/Notes.txt", b"public"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, &context);
    finish_job(&mut workspace);
    for path in [Some("Public/"), None, Some(".Private/"), None] {
        workspace.navigate(path.map(str::to_owned), &context);
        finish_job(&mut workspace);
    }
    workspace.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::GoBack, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.folder.as_deref(), Some("Public/"));
    workspace.dispatch_command(WorkspaceCommand::GoForward, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.folder, None);
    assert!(!workspace.can_step(false));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_hiding_a_folder_returns_to_its_visible_parent_and_clears_the_preview() {
    let fixture = Fixture::new(b"unused.txt");
    let original = stored_zip_entries(&[
        (b"Public/.Private/More/Notes.txt", b"private"),
        (b"Public/Public.txt", b"public"),
    ]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.set_view(ViewMode::Outline, &context);
    finish_job(&mut workspace);
    workspace.query = "Notes".into();
    workspace.filter(&context);
    finish_job(&mut workspace);
    assert!(workspace.rows.is_empty(), "a hidden match left its parent");
    workspace.query.clear();
    workspace.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, &context);
    finish_job(&mut workspace);
    workspace.navigate(Some("Public/.Private/More/".into()), &context);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), &context);
    let info = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1280.0, 800.0),
        1,
        vec![],
    );
    assert!(painted_text_rect(&info, "Visibility").is_some());
    assert!(painted_text_rect(&info, "Hidden").is_some());
    let tree = info.platform_output.accesskit_update.unwrap();
    for field in ["Visibility", "Hidden"] {
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| { node.label() == Some(field) || node.value() == Some(field) }),
            "Missing inspector field {field} in the accessibility tree"
        );
    }
    workspace.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.folder.as_deref(), Some("Public/"));
    assert_eq!(workspace.rows.len(), 1);
    assert_eq!(workspace.rows[0].entry, Some(1));
    assert!(workspace.preview.is_none());
    assert_eq!(workspace.selection_count(), 0);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_duplicate_path_uses_one_record_for_info_preview_extraction_and_edits() {
    let fixture = Fixture::new(b"unused.txt");
    let mut names: Vec<_> = (0..42).map(|i| format!("Filler/{i}.txt")).collect();
    names[2] = "Other/Notes.txt".into();
    // Keep the parent spelling exact. A second spelling of Reports itself
    // would correctly block staging any new path under that folder.
    names[3] = "Reports/notes.txt".into();
    names[15] = "Reports/Notes.txt".into();
    names[41] = names[15].clone();
    let entries: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let bytes: &[u8] = if index == 41 { b"correct" } else { b"old" };
            (name.as_bytes(), bytes)
        })
        .collect();
    let original = stored_zip_entries(&entries);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.set_view(ViewMode::List, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.folder, None);
    workspace.dispatch_command(WorkspaceCommand::ToggleColumn(Column::Index), &context);
    assert_ne!(workspace.column_mask & Column::Index.bit(), 0);
    workspace.select_row_key(&RowKey::Entry(41), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::SortBy(Some(Column::Size)), &context);
    finish_job(&mut workspace);
    for mode in [
        ViewMode::Outline,
        ViewMode::Icons,
        ViewMode::Columns,
        ViewMode::List,
    ] {
        workspace.set_view(mode, &context);
        finish_job(&mut workspace);
        assert_eq!(workspace.selected_entries, BTreeSet::from([41]), "{mode:?}");
        let preview = &workspace.preview.as_ref().unwrap().preview;
        assert_eq!(preview.entry_id, 41);
        assert_eq!(preview.bytes.as_slice(), b"correct");
        assert!(preview.crc32_verified);
    }
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), &context);
    let size = egui::vec2(1280.0, 800.0);
    let info = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let hint = "Index 41 · 2 entries have this path";
    assert!(painted_text_rect(&info, "cb106bbb").is_some());
    assert!(painted_text_rect(&info, hint).is_some());

    workspace.review_extraction_parent(ExtractionScope::Selected, fixture.directory.clone(), false);
    workspace.extraction.placement = Placement::NewDirectory;
    let destination = workspace.extraction.destination.clone();
    start_default_extraction(&mut workspace, &context);
    finish_job(&mut workspace);
    assert_eq!(
        fs::read(destination.join("Reports/Notes.txt")).unwrap(),
        b"correct"
    );
    workspace.begin_inline_rename(&context);
    workspace.inline_rename.as_mut().unwrap().text = "Revised.txt".into();
    workspace.finish_inline_rename(&context, true);
    finish_job(&mut workspace);
    if let Some(editor) = &workspace.inline_rename {
        panic!(
            "Rename still open for {:?}: {:?} {:?}",
            editor.key, editor.collision, workspace.error
        );
    }
    assert!(
        workspace.error.is_none(),
        "{:?} {}",
        workspace.error,
        workspace.status
    );
    assert_eq!(entry_name(&workspace, 15), "Reports/Notes.txt");
    assert_eq!(
        entry_name(&workspace, 41),
        "Reports/Revised.txt",
        "{}",
        workspace.status
    );
    workspace.select_row_key(&RowKey::Entry(41), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), &context);
    let edited = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    assert!(painted_text_rect(&edited, hint).is_none());
    assert!(painted_text_rect(&edited, "cb106bbb").is_some());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

/// Two records of one name, a folder and its file. Every view shows the same
/// entries, so the selection and the open folder stay through all of them.
#[test]
fn every_view_keeps_the_open_folder_and_exactly_the_selected_entries() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Docs/Same.txt", b"first"),
            (b"Docs/Same.txt", b"second"),
            (b"Docs/Sub/Deep.txt", b"deep"),
            (b"Root.txt", b"root"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.navigate(Some("Docs/".into()), &context);
    finish_job(&mut workspace);
    let ids: Vec<_> = workspace
        .document
        .as_ref()
        .unwrap()
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.id)
        .collect();
    let row = |workspace: &ArchiveWorkspace, entry: usize| {
        workspace
            .rows
            .iter()
            .position(|row| row.entry == Some(entry))
    };
    let second = row(&workspace, 1).expect("the second record");
    workspace.select_row(second, egui::Modifiers::NONE);
    let subject = BTreeSet::from([ids[1]]);
    assert_eq!(workspace.selected_entries, subject);

    for mode in [
        ViewMode::Icons,
        ViewMode::Columns,
        ViewMode::List,
        ViewMode::FlatList,
        ViewMode::Outline,
    ] {
        workspace.set_view(mode, &context);
        finish_job(&mut workspace);
        assert_eq!(workspace.folder.as_deref(), Some("Docs/"), "{mode:?}");
        assert_eq!(workspace.selected_entries, subject, "{mode:?}");
        for shown in [0, 1] {
            assert!(row(&workspace, shown).is_some(), "{mode:?}: {shown}");
        }
        // Columns keeps the parent folder beside the open one.
        let parents = mode == ViewMode::Columns;
        assert_eq!(row(&workspace, 3).is_some(), parents, "{mode:?}");
    }
    workspace.dispatch_command(WorkspaceCommand::GoBack, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.folder, None);
}
