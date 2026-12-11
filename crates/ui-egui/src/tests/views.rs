//! What the views have in common (#51).

use super::*;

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
