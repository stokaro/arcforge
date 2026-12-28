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
