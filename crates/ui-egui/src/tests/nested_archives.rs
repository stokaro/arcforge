//! An archive inside another, opened in the same window as one more level
//! of its navigation (#54, `docs/decisions/nested-archives.md`).

use std::sync::Weak;

use super::*;
use crate::open_choice::DoubleClick;
use crate::row_menu::{MenuCommand, MenuEntry};

/// A fixture whose archive holds `entries`.
fn outer_fixture(entries: &[(&[u8], &[u8])]) -> Fixture {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, stored_zip_entries(entries)).unwrap();
    fixture
}

fn entry_id(workspace: &ArchiveWorkspace, name: &str) -> EntryId {
    entry_ids(workspace, name)[0]
}

fn entry_ids(workspace: &ArchiveWorkspace, name: &str) -> Vec<EntryId> {
    let ids: Vec<_> = workspace
        .document
        .as_ref()
        .unwrap()
        .snapshot
        .entries
        .iter()
        .filter(|entry| entry.name.display == name)
        .map(|entry| entry.id)
        .collect();
    assert!(!ids.is_empty(), "no entry named {name}");
    ids
}

/// The names of the entries of the level the window shows.
fn names(workspace: &ArchiveWorkspace) -> Vec<String> {
    workspace
        .document
        .as_ref()
        .unwrap()
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.clone())
        .collect()
}

fn select(workspace: &mut ArchiveWorkspace, id: EntryId, context: &egui::Context) {
    workspace.select_row_key(&RowKey::Entry(id), egui::Modifiers::NONE, context);
    finish_job(workspace);
    assert_eq!(workspace.selected, Some(id));
}

fn go(workspace: &mut ArchiveWorkspace, command: WorkspaceCommand, context: &egui::Context) {
    workspace.dispatch_command(command, context);
    finish_job(workspace);
}

/// The folder and selection the window shows, as a level is left.
fn shown(workspace: &ArchiveWorkspace) -> (Option<String>, Option<EntryId>, Vec<EntryId>) {
    (
        workspace.folder.clone(),
        workspace.selected,
        workspace.selected_entries.iter().copied().collect(),
    )
}

/// The private copies the process session holds whose names contain
/// `token`: the copy of an entry is named after it.
fn copies_named(token: &str) -> Vec<PathBuf> {
    let session = arcforge_core::archive::temporary::process_session().unwrap();
    let mut found = Vec::new();
    let mut pending = vec![session.path().to_path_buf()];
    while let Some(folder) = pending.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if entry.file_name().to_string_lossy().contains(token) {
                found.push(path);
            }
        }
    }
    found
}

fn menu_item<'a>(entries: &'a [MenuEntry], title: &str) -> Option<(&'a MenuCommand, bool)> {
    let title = crate::new_archive::platform_case(title);
    entries.iter().find_map(|entry| match entry {
        MenuEntry::Item {
            title: shown,
            command,
            enabled,
            ..
        } if *shown == title => Some((command, *enabled)),
        _ => None,
    })
}

fn row_menu_for(
    workspace: &mut ArchiveWorkspace,
    id: EntryId,
    context: &egui::Context,
) -> Vec<MenuEntry> {
    select(workspace, id, context);
    let document = workspace.document.clone().unwrap();
    workspace.row_menu(&document, &RowKey::Entry(id))
}

fn title_chain(names: &[&str]) -> String {
    let separator = if cfg!(windows) { " - " } else { " — " };
    names.join(separator)
}

#[test]
fn a_system_open_of_the_outer_archive_preserves_the_nested_view() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"child.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"inside.zip", &inner)]);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.open_file(entry_id(&workspace, "inside.zip"), &context);
    finish_job(&mut workspace);
    let child = entry_id(&workspace, "child.txt");
    select(&mut workspace, child, &context);

    workspace.open_files_from_system(vec![fixture.path.clone()], 0, &context);

    assert!(workspace.current.is_none());
    assert_eq!(workspace.levels.depth(), 1);
    assert_eq!(workspace.selected, Some(child));
    assert_eq!(names(&workspace), ["child.txt"]);
}

#[test]
fn conversion_names_the_nested_archive_and_reviews_its_own_entries() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"child.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"docs/inside.zip", &inner), (b"outer.txt", b"beta")]);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.open_file(entry_id(&workspace, "docs/inside.zip"), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1);
    let (suggestion, _) = workspace.conversion_picker_request().unwrap();
    assert_eq!(suggestion, "inside converted.7z");

    let shown = Arc::new(std::sync::Mutex::new(Vec::<lifecycle::NativeAlert>::new()));
    let record = Arc::clone(&shown);
    workspace.set_native_alerts(Box::new(move |alert, _| {
        record.lock().unwrap().push(alert);
        Box::pin(std::future::pending())
    }));
    let output = fixture.directory.join("nested.tar");
    workspace.conversion_destination_picked(Some(output.clone()), None, &context);
    finish_job(&mut workspace);
    workspace.service_conversion_review(&NoNativeParent, &context);
    {
        let detail = &shown.lock().unwrap()[0].detail;
        assert!(detail.contains("fixture.zip › docs/inside.zip"), "{detail}");
        assert!(detail.contains("1 entry"));
    }
    workspace.answer_conversion_review(lifecycle::NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert!(output.exists(), "{:?}", workspace.error);
    assert_eq!(names(&workspace), ["child.txt"]);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_back_and_forward_keep_the_child_after_an_ancestor_path_click() {
    let inner = stored_zip_entries(&[(b"a.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"docs/inner.zip", &inner)]);
    for cancel in [false, true] {
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        workspace.navigate(Some("docs/".into()), &context);
        finish_job(&mut workspace);
        let id = entry_id(&workspace, "docs/inner.zip");
        select(&mut workspace, id, &context);
        workspace.open_file(id, &context);
        finish_job(&mut workspace);
        assert_eq!(workspace.levels.depth(), 1);
        workspace.go_to_path(0, None, &context);
        assert_eq!(workspace.levels.depth(), 0);
        assert!(workspace.current.is_some());
        if cancel {
            workspace.cancel();
        } else {
            finish_job(&mut workspace);
            assert_eq!(workspace.applied_folder, None);
            assert_eq!(workspace.selection_count(), 0);
            workspace.dispatch_command(WorkspaceCommand::GoBack, &context);
        }
        finish_job(&mut workspace);
        assert_eq!(
            shown(&workspace),
            (Some("docs/".into()), Some(id), vec![id])
        );
        assert_eq!(workspace.keyboard_row_key(), Some(RowKey::Entry(id)));
    }
}

#[test]
fn an_archive_opens_in_the_window_and_back_returns_to_its_folder_with_it_selected() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"a.txt", b"alpha"), (b"sub/b.txt", b"beta")]);
    let fixture = outer_fixture(&[
        (b"docs/inner.zip", &inner),
        (b"docs/readme.txt", b"readme"),
        (b"top.txt", b"top"),
    ]);
    let mut workspace = opened_workspace(&fixture, &context);
    let parent = workspace.document.clone().unwrap();
    workspace.navigate(Some("docs/".into()), &context);
    finish_job(&mut workspace);
    let inner_id = entry_id(&workspace, "docs/inner.zip");
    select(&mut workspace, inner_id, &context);

    // A double-click copies the entry on the worker; the parent stays on
    // screen and holds still until the child opens.
    workspace.open_file(inner_id, &context);
    assert!(workspace.blocks_selection);
    assert!(workspace.toolbar_state().can_cancel);
    assert_eq!(workspace.status, "Opening “inner.zip”…");
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(workspace.levels.depth(), 1);
    assert_eq!(names(&workspace), ["a.txt", "sub/b.txt"]);
    assert_eq!(workspace.folder, None);
    assert!(workspace.selected.is_none());
    let state = workspace.toolbar_state();
    assert_eq!(state.title, "inner.zip");
    assert_eq!(state.subtitle, "in fixture.zip › docs");
    assert_eq!(
        workspace.portable_window_title(),
        title_chain(&["inner.zip", "fixture.zip", "ArcForge"])
    );
    // At the child's root, Back and Enclosing Folder lead to the parent.
    assert!(state.can_go_back);
    assert!(state.can_go_to_enclosing_folder);
    assert!(!state.can_go_forward);
    assert!(state.can_add && !state.can_save && !state.can_save_as);

    workspace.navigate(Some("sub/".into()), &context);
    finish_job(&mut workspace);
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    assert_eq!(
        (workspace.levels.depth(), workspace.folder.clone()),
        (1, None)
    );

    // Back at the child's root returns to the parent as it was, in the
    // folder that holds the entry, with the entry selected and shown.
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    assert_eq!(workspace.levels.depth(), 0);
    assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &parent));
    assert_eq!(
        shown(&workspace),
        (Some("docs/".into()), Some(inner_id), vec![inner_id])
    );
    let row = workspace
        .rows
        .iter()
        .position(|row| row_key(&parent, *row) == RowKey::Entry(inner_id));
    assert!(row.is_some());
    assert_eq!(workspace.reveal_keyboard_row, row);
    let state = workspace.toolbar_state();
    assert_eq!(
        (state.title.as_str(), state.subtitle.as_str()),
        ("fixture.zip", "")
    );
    assert_eq!(
        workspace.portable_window_title(),
        title_chain(&["fixture.zip", "ArcForge"])
    );
    assert!(state.can_go_forward);

    // Forward opens the child again where it was left: at its root, with
    // sub/ ahead.
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(
        (workspace.levels.depth(), workspace.folder.clone()),
        (1, None)
    );
    assert!(workspace.toolbar_state().can_go_forward);
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(workspace.folder.as_deref(), Some("sub/"));

    // Enclosing Folder climbs the child's folders, then leaves it.
    go(
        &mut workspace,
        WorkspaceCommand::GoToEnclosingFolder,
        &context,
    );
    assert_eq!(
        (workspace.levels.depth(), workspace.folder.clone()),
        (1, None)
    );
    go(
        &mut workspace,
        WorkspaceCommand::GoToEnclosingFolder,
        &context,
    );
    assert_eq!(workspace.levels.depth(), 0);
    assert_eq!(
        shown(&workspace),
        (Some("docs/".into()), Some(inner_id), vec![inner_id])
    );
}

#[test]
fn an_unsupported_child_stays_read_only_and_says_why() {
    let context = egui::Context::default();
    let inner = super::large_open::ustar(&[("a.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"inner.tar", &inner)]);
    let mut workspace = opened_workspace(&fixture, &context);
    let inner_id = entry_id(&workspace, "inner.tar");
    select(&mut workspace, inner_id, &context);
    assert!(workspace.toolbar_state().can_delete);
    go(
        &mut workspace,
        WorkspaceCommand::OpenSelectedFolder,
        &context,
    );
    assert_eq!(workspace.levels.depth(), 1);

    let a = entry_id(&workspace, "a.txt");
    select(&mut workspace, a, &context);
    let state = workspace.toolbar_state();
    // Reading works; every edit is off, with the reason Info gives.
    assert!(state.can_extract_selected && state.can_test && state.can_preview);
    assert!(!state.can_delete && !state.can_rename && !state.can_new_folder);
    assert!(!state.can_add && !state.can_move && !state.can_edit_comment);
    assert!(!state.can_save && !state.can_save_as);
    // A TAR has no other reading.
    assert!(!state.can_open_as);
    let document = workspace.document.clone().unwrap();
    let reasons = unavailable_reasons(document.snapshot.capabilities());
    assert!(
        reasons
            .iter()
            .any(|reason| reason.starts_with("This archive is inside “")
                && reason.contains("fixture.zip")),
        "{reasons:?}"
    );
    // The row menu keeps the edit commands, turned off.
    let menu = row_menu_for(&mut workspace, a, &context);
    for title in ["Rename…", "New Folder", "Cut", "Delete Selected"] {
        assert_eq!(
            menu_item(&menu, title).map(|(_, enabled)| enabled),
            Some(false),
            "{title}"
        );
    }
}

#[test]
fn go_open_and_the_row_menu_open_an_archive_and_other_files_keep_their_app() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"a.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"inner.zip", &inner), (b"notes.txt", b"plain notes\n")]);
    let mut workspace = opened_workspace(&fixture, &context);
    let inner_id = entry_id(&workspace, "inner.zip");
    let notes = entry_id(&workspace, "notes.txt");

    // An archive by its name: Open Archive comes first, and Go > Open and
    // a double-click open it in the window.
    let menu = row_menu_for(&mut workspace, inner_id, &context);
    assert!(matches!(
        menu.first(),
        Some(MenuEntry::Item {
            command: MenuCommand::OpenArchive(id),
            enabled: true,
            ..
        }) if *id == inner_id
    ));
    assert!(menu_item(&menu, "Open as Archive").is_none());
    assert_eq!(workspace.double_click(inner_id), DoubleClick::Window);
    assert!(workspace.toolbar_state().can_open_selected_folder);
    workspace.run_menu_command(MenuCommand::OpenArchive(inner_id), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1);
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    assert_eq!(workspace.levels.depth(), 0);

    // Any other file goes to its app on a double-click, and Open as
    // Archive tries its content.
    let menu = row_menu_for(&mut workspace, notes, &context);
    assert!(matches!(
        menu.first(),
        Some(MenuEntry::Item {
            command: MenuCommand::OpenItem(id),
            ..
        }) if *id == notes
    ));
    assert_eq!(
        menu_item(&menu, "Open as Archive").map(|(command, enabled)| (command.clone(), enabled)),
        Some((MenuCommand::OpenArchive(notes), true))
    );
    assert!(menu_item(&menu, "Open Archive").is_none());
    assert_eq!(workspace.double_click(notes), DoubleClick::Look);
    assert!(workspace.toolbar_state().can_open_selected_folder);
}

#[test]
fn three_levels_name_their_chain_and_the_path_bar_returns_to_any_of_them() {
    let context = egui::Context::default();
    let three = stored_zip_entries(&[(b"deep.txt", b"deep")]);
    let two = stored_zip_entries(&[(b"x/three.zip", &three)]);
    let one = stored_zip_entries(&[(b"two.zip", &two)]);
    let fixture = outer_fixture(&[(b"a/one.zip", &one), (b"b.txt", b"b")]);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.native_archive_path_bounds = Some(egui::Rect::ZERO);
    let file = workspace.document.clone().unwrap();
    workspace.navigate(Some("a/".into()), &context);
    finish_job(&mut workspace);
    let one_id = entry_id(&workspace, "a/one.zip");
    workspace.open_entry_as_archive(one_id, &context);
    finish_job(&mut workspace);
    let level1 = Arc::downgrade(workspace.document.as_ref().unwrap());
    let two_id = entry_id(&workspace, "two.zip");
    workspace.open_entry_as_archive(two_id, &context);
    finish_job(&mut workspace);
    let level2 = Arc::downgrade(workspace.document.as_ref().unwrap());
    workspace.navigate(Some("x/".into()), &context);
    finish_job(&mut workspace);
    let three_id = entry_id(&workspace, "x/three.zip");
    workspace.open_entry_as_archive(three_id, &context);
    finish_job(&mut workspace);
    let level3 = Arc::downgrade(workspace.document.as_ref().unwrap());
    assert_eq!(workspace.levels.depth(), 3);
    assert_eq!(names(&workspace), ["deep.txt"]);

    let state = workspace.toolbar_state();
    assert_eq!(state.title, "three.zip");
    assert_eq!(state.subtitle, "in fixture.zip › a › one.zip › two.zip › x");
    assert_eq!(
        workspace.portable_window_title(),
        title_chain(&["three.zip", "two.zip", "one.zip", "fixture.zip", "ArcForge"])
    );
    let (_, parts, leaf) = workspace.native_archive_path().unwrap();
    use ArchivePathLevel::{Archive, Folder};
    assert_eq!(
        parts,
        [
            Archive("fixture.zip".into()),
            Folder("a".into()),
            Archive("one.zip".into()),
            Archive("two.zip".into()),
            Folder("x".into()),
            Archive("three.zip".into())
        ]
    );
    assert_eq!(leaf, None);

    // The folder that holds three.zip returns to it with three.zip
    // selected and keeps it ahead.
    workspace.open_archive_path_level(4, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 2);
    assert_eq!(
        shown(&workspace),
        (Some("x/".into()), Some(three_id), vec![three_id])
    );
    assert!(level3.upgrade().is_none(), "a level left is released");
    assert!(workspace.toolbar_state().can_go_forward);

    // Two levels at once, to the file's folder a/ with one.zip selected.
    workspace.open_archive_path_level(1, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 0);
    assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &file));
    assert_eq!(
        shown(&workspace),
        (Some("a/".into()), Some(one_id), vec![one_id])
    );
    assert!(level1.upgrade().is_none() && level2.upgrade().is_none());

    // Forward goes back down the chain, each level where it was left.
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(
        (workspace.levels.depth(), workspace.folder.clone()),
        (1, None)
    );
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(workspace.levels.depth(), 2);
    assert_eq!(workspace.folder.as_deref(), Some("x/"));
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(workspace.levels.depth(), 3);
    assert_eq!(names(&workspace), ["deep.txt"]);
    assert!(!workspace.toolbar_state().can_go_forward);

    // The file's own root is a new place: nothing is ahead any more.
    workspace.open_archive_path_level(0, &context);
    finish_job(&mut workspace);
    assert_eq!(
        (workspace.levels.depth(), workspace.folder.clone()),
        (0, None)
    );
    assert!(!workspace.toolbar_state().can_go_forward);
}

#[test]
fn two_entries_with_the_same_name_open_as_different_children() {
    let context = egui::Context::default();
    let first = stored_zip_entries(&[(b"first.txt", b"1")]);
    let second = stored_zip_entries(&[(b"second.txt", b"2")]);
    let fixture = outer_fixture(&[(b"dup.zip", &first), (b"dup.zip", &second)]);
    let mut workspace = opened_workspace(&fixture, &context);
    let ids = entry_ids(&workspace, "dup.zip");
    assert_eq!(ids.len(), 2);

    workspace.open_entry_as_archive(ids[1], &context);
    finish_job(&mut workspace);
    assert_eq!(names(&workspace), ["second.txt"]);
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    assert_eq!(shown(&workspace), (None, Some(ids[1]), vec![ids[1]]));
    // Forward opens the entry it left, not the first one by that name.
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(names(&workspace), ["second.txt"]);
    go(&mut workspace, WorkspaceCommand::GoBack, &context);

    workspace.open_entry_as_archive(ids[0], &context);
    finish_job(&mut workspace);
    assert_eq!(names(&workspace), ["first.txt"]);
    go(
        &mut workspace,
        WorkspaceCommand::GoToEnclosingFolder,
        &context,
    );
    assert_eq!(shown(&workspace), (None, Some(ids[0]), vec![ids[0]]));
}

#[test]
fn stop_during_a_nested_open_keeps_the_parent_as_it_was_and_no_copy() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"a.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"docs/stopped-nested-copy.zip", &inner)]);
    let mut workspace = opened_workspace(&fixture, &context);
    let parent = workspace.document.clone().unwrap();
    workspace.navigate(Some("docs/".into()), &context);
    finish_job(&mut workspace);
    let id = entry_id(&workspace, "docs/stopped-nested-copy.zip");
    select(&mut workspace, id, &context);
    let generation = workspace.generation;

    workspace.open_entry_as_archive(id, &context);
    assert!(workspace.nested_opening.is_some());
    workspace.cancel();
    assert!(workspace.current.is_none());
    assert!(workspace.nested_opening.is_none());
    assert!(!workspace.blocks_selection);
    assert_eq!(workspace.levels.depth(), 0);
    assert_eq!(workspace.generation, generation);
    assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &parent));
    assert_eq!(
        shown(&workspace),
        (Some("docs/".into()), Some(id), vec![id])
    );
    assert_eq!(
        workspace.status,
        "“stopped-nested-copy.zip” was not opened."
    );
    assert!(workspace.error.is_none());

    // The stopped open ends on a thread of its own, beside the next job. Its
    // reply, and the copy it made, are then dropped.
    workspace.navigate(None, &context);
    finish_job(&mut workspace);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while workspace.worker.as_ref().unwrap().opens_running() > 0
        || !copies_named("stopped-nested-copy").is_empty()
    {
        assert!(std::time::Instant::now() < deadline, "the copy stays");
        std::thread::sleep(std::time::Duration::from_millis(2));
        workspace.poll();
    }
    assert_eq!(workspace.levels.depth(), 0);
}

/// The open of an entry the test holds: its job waits until the test runs
/// it and sends the reply.
struct HeldOpen {
    request: Request,
    requests: std::sync::mpsc::Receiver<Request>,
    replies: std::sync::mpsc::SyncSender<Reply>,
}

/// A child at its root, `one.zip` inside the fixture's `a/`, opening its
/// entry `two.zip` with the job held.
fn opening_a_held_grandchild(
    fixture: &Fixture,
    context: &egui::Context,
) -> (ArchiveWorkspace, HeldOpen) {
    let mut workspace = opened_workspace(fixture, context);
    workspace.native_archive_path_bounds = Some(egui::Rect::ZERO);
    let one = entry_id(&workspace, "a/one.zip");
    workspace.open_entry_as_archive(one, context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1);
    let two = entry_id(&workspace, "two.zip");
    select(&mut workspace, two, context);
    let (worker, requests, replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    workspace.open_entry_as_archive(two, context);
    let request = requests.try_recv().expect("the copy starts");
    assert!(matches!(request.task, Task::OpenNested { .. }));
    (
        workspace,
        HeldOpen {
            request,
            requests,
            replies,
        },
    )
}

fn grandchild_fixture() -> Fixture {
    let two = stored_zip_entries(&[(b"deep.txt", b"deep")]);
    let one = stored_zip_entries(&[(b"two.zip", &two), (b"x/notes.txt", b"notes")]);
    let fixture = outer_fixture(&[(b"a/one.zip", &one), (b"b.txt", b"b")]);
    fs::write(
        fixture.directory.join("other.zip"),
        stored_zip(b"other.txt", b"other"),
    )
    .unwrap();
    fixture
}

/// While an entry is copied to open as an archive, the window holds still
/// as for any file operation: nothing that would replace the copy's job or
/// leave the level is available, from the toolbar, a menu, a shortcut, the
/// path bar or a drop, until the copy ends or Stop ends it (#54).
#[test]
fn the_parent_holds_still_while_an_entry_opens_as_an_archive() {
    let context = egui::Context::default();
    let fixture = grandchild_fixture();
    let (mut workspace, held) = opening_a_held_grandchild(&fixture, &context);
    let request = &held.request;
    let child = workspace.document.clone().unwrap();
    let two = entry_id(&workspace, "two.zip");

    assert!(!workspace.workspace_idle());
    let state = workspace.toolbar_state();
    assert!(state.can_cancel);
    assert!(!state.can_go_back && !state.can_go_forward);
    assert!(!state.can_go_to_enclosing_folder && !state.can_open_selected_folder);
    assert!(!state.can_search && !state.can_change_view);

    // Commands that reach the window anyway change nothing.
    for command in [
        WorkspaceCommand::GoBack,
        WorkspaceCommand::GoToEnclosingFolder,
        WorkspaceCommand::OpenSelectedFolder,
        WorkspaceCommand::SearchQuery("deep".into()),
        WorkspaceCommand::ViewFlat,
        WorkspaceCommand::ToggleFoldersFirst,
    ] {
        workspace.dispatch_command(command, &context);
    }
    workspace.step_history(true, &context);
    workspace.open_archive_path_level(0, &context);
    assert!(!workspace.leave_levels(1, &context));
    workspace.navigate(Some("x/".into()), &context);
    workspace.handle_disk_drop(vec![fixture.directory.join("other.zip")], &context);
    workspace.open(fixture.directory.join("other.zip"), &context);
    workspace.open_entry_as_archive(two, &context);

    assert!(
        held.requests.try_recv().is_err(),
        "no job replaced the copy"
    );
    assert!(!request.cancel.is_cancelled(), "the copy goes on");
    assert_eq!(workspace.current, Some(request.ticket));
    assert!(workspace.nested_opening.is_some());
    assert_eq!(workspace.levels.depth(), 1);
    assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &child));
    assert_eq!(shown(&workspace), (None, Some(two), vec![two]));
    assert_eq!(workspace.query, "");
    assert_eq!(workspace.view_mode, workspace.applied_view_mode);
    assert_eq!(workspace.list_order, workspace.applied_list_order);

    // The copy ends and the grandchild opens.
    let report: crate::jobs::ReportProgress = Arc::new(|_| {});
    let result = crate::jobs::execute(request, &report);
    held.replies
        .send(Reply {
            ticket: request.ticket,
            result,
        })
        .unwrap();
    workspace.poll();
    assert!(workspace.nested_opening.is_none());
    assert_eq!(workspace.levels.depth(), 2, "{}", workspace.status);
    assert_eq!(names(&workspace), ["deep.txt"]);
}

/// A file dropped on the window, an archive chosen in the Files sidebar
/// and any other open while an entry opens as an archive say to wait or
/// stop; nothing replaces the copy (#54).
#[test]
fn a_drop_or_the_files_sidebar_during_a_nested_open_says_to_wait() {
    let context = egui::Context::default();
    let fixture = grandchild_fixture();
    let (mut workspace, held) = opening_a_held_grandchild(&fixture, &context);
    let other = fixture.directory.join("other.zip");
    let wait = Some("Wait for “two.zip” to open, or request cancellation.".to_owned());
    assert_eq!(workspace.error, None);

    workspace.handle_disk_drop(vec![other.clone()], &context);
    assert_eq!(workspace.error, wait, "a drop");
    workspace.error = None;
    workspace.open_files_archive(other.clone(), &context);
    assert_eq!(workspace.error, wait, "the Files sidebar");
    workspace.error = None;
    workspace.open(other, &context);
    assert_eq!(workspace.error, wait, "another open");

    assert!(
        held.requests.try_recv().is_err(),
        "no job replaced the copy"
    );
    assert!(!held.request.cancel.is_cancelled());
    assert!(workspace.nested_opening.is_some());
    assert_eq!(workspace.levels.depth(), 1);
}

/// The controls above the list look as they act while the copy runs: Back
/// and the level's name, which opens its root, are dimmed with the rest
/// of the window, and lead elsewhere again once the copy has ended (#54).
#[test]
fn the_navigation_bar_is_dimmed_while_an_entry_opens_as_an_archive() {
    use egui::accesskit::Role;

    let context = egui::Context::default();
    context.enable_accesskit();
    let fixture = grandchild_fixture();
    let (mut workspace, held) = opening_a_held_grandchild(&fixture, &context);
    let mut frame_index = 0;
    let mut dimmed = |workspace: &mut ArchiveWorkspace| {
        frame_index += 1;
        let update = super::native_workspace_frame(
            &context,
            workspace,
            egui::vec2(1100.0, 680.0),
            frame_index,
            Vec::new(),
        )
        .platform_output
        .accesskit_update
        .expect("enabled accessibility tree");
        ["Back", "one.zip"].map(|label| {
            update
                .nodes
                .iter()
                .find(|(_, node)| node.role() == Role::Button && node.label() == Some(label))
                .unwrap_or_else(|| panic!("no {label} button"))
                .1
                .is_disabled()
        })
    };
    assert_eq!(dimmed(&mut workspace), [true, true]);

    drop(held.replies);
    workspace.poll();
    assert!(workspace.workspace_idle());
    assert_eq!(dimmed(&mut workspace), [false, false]);
}

/// A nested open whose worker stops without a reply ends there: the
/// window says so and holds no trace of it, so a later Stop speaks of the
/// job it stops (#54).
#[test]
fn a_nested_open_that_ends_without_a_reply_leaves_nothing_behind() {
    let context = egui::Context::default();
    let fixture = grandchild_fixture();
    let (mut workspace, held) = opening_a_held_grandchild(&fixture, &context);
    drop(held.replies);
    workspace.poll();
    assert!(workspace.current.is_none());
    assert!(workspace.nested_opening.is_none());
    assert!(workspace.workspace_idle());
    assert_eq!(
        workspace.status,
        "The worker stopped before “two.zip” opened."
    );
    assert_eq!(workspace.levels.depth(), 1);

    // A new worker takes the next job; Stop speaks of it.
    workspace.navigate(Some("x/".into()), &context);
    assert!(workspace.current.is_some());
    workspace.cancel();
    assert_eq!(
        workspace.status,
        "Operation canceled; the archive was not changed."
    );
}

/// Forward opens the child the window left by its entry's identity in the
/// parent: a new reading of the parent's filenames gives the entry another
/// name, and the child still opens, under that name (#54).
#[test]
fn forward_opens_the_same_entry_after_its_name_is_read_in_another_encoding() {
    use super::filename_review::ReviewScope;
    use arcforge_core::archive::{FilenameChoice, FilenameEncoding};
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"a.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"\x80\x81.zip", &inner), (b"b.txt", b"b")]);
    let mut workspace = opened_workspace(&fixture, &context);
    let id = workspace.document.as_ref().unwrap().snapshot.entries[0].id;
    let before = names(&workspace)[0].clone();
    workspace.open_entry_as_archive(id, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    assert_eq!(workspace.levels.depth(), 0);

    // The names read as CP866: the same entry, another name.
    workspace.dispatch_command(WorkspaceCommand::FilenameEncoding, &context);
    finish_job(&mut workspace);
    workspace.preview_filename_choice(
        ReviewScope::Archive,
        FilenameChoice {
            encoding: Some(FilenameEncoding::Cp866),
            ..FilenameChoice::default()
        },
        &context,
    );
    finish_job(&mut workspace);
    accept_filename_review(&mut workspace, &context);
    assert_eq!(names(&workspace)[0], "АБ.zip");
    assert_ne!(before, "АБ.zip");
    assert!(workspace.toolbar_state().can_go_forward);

    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);
    assert_eq!(names(&workspace), ["a.txt"]);
    assert_eq!(workspace.toolbar_state().title, "АБ.zip");
    assert_eq!(
        workspace
            .levels
            .current_entry()
            .map(|entry| entry.name.as_str()),
        Some("АБ.zip")
    );
}

/// Back shows the parent as it was, the selected entry's preview included,
/// with no new read (#54).
#[test]
fn back_shows_the_entry_s_preview_again() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"a.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"docs/inner.zip", &inner)]);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.navigate(Some("docs/".into()), &context);
    finish_job(&mut workspace);
    let id = entry_id(&workspace, "docs/inner.zip");
    select(&mut workspace, id, &context);
    let preview_of = |workspace: &ArchiveWorkspace| {
        workspace
            .preview
            .as_ref()
            .map(|preview| preview.preview.entry_id)
    };
    assert_eq!(preview_of(&workspace), Some(id), "{}", workspace.status);

    workspace.open_file(id, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1);
    assert_eq!(preview_of(&workspace), None);
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    assert_eq!(workspace.levels.depth(), 0);
    assert_eq!(
        shown(&workspace),
        (Some("docs/".into()), Some(id), vec![id])
    );
    assert!(workspace.current.is_none(), "nothing is read again");
    assert_eq!(preview_of(&workspace), Some(id));
}

/// An entry whose copy needs more memory for the parent's decoder than is
/// available asks with the memory alert a file gets, naming the entry and
/// its parent. Open Anyway agrees to the amount for the parent, whose
/// decoder needs it, and copies the entry again; Forward then copies it
/// with that agreement and does not ask again (#54). The capture-only
/// memory source stands in for a machine short of memory.
#[cfg(feature = "native-capture")]
#[test]
fn an_entry_past_the_memory_available_asks_and_open_anyway_keeps_the_parent_s_agreement() {
    use crate::open_failure::{FailureAction, Pending};
    use arcforge_core::archive::memory::capture_memory;
    let _memory = super::hold_capture_memory();
    let inner = stored_zip_entries(&[(b"a.txt", b"alpha")]);
    let fixture = Fixture::new(b"unused.txt");
    let path = fixture.directory.join("Field Notes.zip.zst");
    // One raw block in a frame with a 512 MiB window and no content size:
    // its decoder needs the whole window.
    let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, 19 << 3];
    frame.extend_from_slice(&(1 | (inner.len() as u32) << 3).to_le_bytes()[..3]);
    frame.extend_from_slice(&inner);
    fs::write(&path, frame).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_alerts(Box::new(|_, _| Box::pin(std::future::pending())));
    capture_memory::set(Some(64 << 30));
    workspace.open(path, &context);
    finish_job(&mut workspace);
    let parent = workspace.document.clone().expect("the frame opens");
    let id = parent.snapshot.entries[0].id;

    capture_memory::set(Some(64 << 20));
    workspace.open_entry_as_archive(id, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 0);
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        capture_memory::set(None);
        panic!(
            "the memory alert asks: {} {:?}",
            workspace.status, workspace.error
        );
    };
    assert!(
        failed
            .memory_needed()
            .is_some_and(|needed| needed > 64 << 20),
        "{:?}",
        failed.diagnosis
    );
    assert!(
        workspace
            .failure_actions(&failed)
            .iter()
            .any(|action| matches!(action, FailureAction::OpenAnyway))
    );
    assert!(
        workspace
            .status
            .starts_with("“Field Notes.zip” in “Field Notes.zip.zst” needs "),
        "{}",
        workspace.status
    );

    workspace.answer_open_failure(&failed, Some(FailureAction::OpenAnyway), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);
    assert_eq!(names(&workspace), ["a.txt"]);
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    assert!(parent.agreed_memory().is_some());
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    capture_memory::set(None);
    assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);
    assert!(workspace.open_failure.is_none());
}

/// The memory the user agreed to for the parent is for the parent's
/// decoders, which copy the entry. A child whose own open needs more than
/// is available asks with the memory alert, as a file does, and Open
/// Anyway agrees to the amount for the child alone (#54). The
/// capture-only memory source stands in for a machine short of memory.
#[cfg(feature = "native-capture")]
#[test]
fn a_child_that_needs_memory_to_open_asks_whatever_the_parent_was_given() {
    use crate::open_failure::{FailureAction, Pending};
    use arcforge_core::archive::memory::capture_memory;
    const AGREED: u64 = 1 << 30;
    let _memory = super::hold_capture_memory();
    // One raw block in a frame with a 512 MiB window and no content size:
    // its decoder needs the whole window.
    let text = b"Field notes.\n";
    let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, 19 << 3];
    frame.extend_from_slice(&(1 | (text.len() as u32) << 3).to_le_bytes()[..3]);
    frame.extend_from_slice(text);
    let fixture = outer_fixture(&[(b"Field Notes.zst", &frame)]);
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_alerts(Box::new(|_, _| Box::pin(std::future::pending())));
    let parent = workspace.document.clone().unwrap();
    parent.agree_memory(Some(AGREED));
    let id = entry_id(&workspace, "Field Notes.zst");

    capture_memory::set(Some(64 << 20));
    workspace.open_entry_as_archive(id, &context);
    finish_job(&mut workspace);
    let asked = workspace.open_failure.take();
    let Some(Pending::Ask(failed)) = asked else {
        capture_memory::set(None);
        panic!(
            "the child's open asks: depth {}, {} {:?}",
            workspace.levels.depth(),
            workspace.status,
            workspace.error
        );
    };
    assert_eq!(workspace.levels.depth(), 0);
    assert!(!failed.nested.as_ref().unwrap().from_copy);
    let needed = failed.memory_needed().expect("the amount the child needs");
    assert!(needed > 512 << 20 && needed < AGREED, "{needed}");
    assert!(
        workspace
            .failure_actions(&failed)
            .iter()
            .any(|action| matches!(action, FailureAction::OpenAnyway))
    );
    assert!(
        workspace
            .status
            .starts_with("“Field Notes.zst” in “fixture.zip” needs "),
        "{}",
        workspace.status
    );

    workspace.answer_open_failure(&failed, Some(FailureAction::OpenAnyway), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);
    let child = workspace.document.clone().unwrap();
    assert_eq!(child.agreed_memory(), Some(needed));
    assert_eq!(parent.agreed_memory(), Some(AGREED));

    // The amount went with the child's level: Forward opens a new copy,
    // which asks again.
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    capture_memory::set(None);
    assert_eq!(workspace.levels.depth(), 0);
    assert!(matches!(workspace.open_failure, Some(Pending::Ask(_))));
    assert_eq!(parent.agreed_memory(), Some(AGREED));
}

#[test]
fn an_entry_that_is_not_an_archive_says_why_and_keeps_the_parent() {
    let context = egui::Context::default();
    let fixture = outer_fixture(&[
        (
            b"docs/fake-nested-detect.zip",
            b"This is plain text, not an archive at all.\n",
        ),
        (b"docs/empty.zip", b""),
        (b"docs/notes.txt", b"plain notes\n"),
    ]);
    let mut workspace = opened_workspace(&fixture, &context);
    let parent = workspace.document.clone().unwrap();
    workspace.navigate(Some("docs/".into()), &context);
    finish_job(&mut workspace);
    let fake = entry_id(&workspace, "docs/fake-nested-detect.zip");
    select(&mut workspace, fake, &context);

    // Named as an archive, so a double-click tries it; its content decides.
    workspace.open_file(fake, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 0);
    assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &parent));
    assert_eq!(
        shown(&workspace),
        (Some("docs/".into()), Some(fake), vec![fake])
    );
    assert!(
        workspace
            .status
            .starts_with("“fake-nested-detect.zip” in “fixture.zip” is "),
        "{}",
        workspace.status
    );
    assert!(
        workspace.status.contains("not an archive"),
        "{}",
        workspace.status
    );
    let alert = workspace.open_failure_alert().expect("an alert says why");
    assert!(
        alert.question.contains("fake-nested-detect.zip"),
        "{alert:?}"
    );
    assert!(copies_named("fake-nested-detect").is_empty());
    workspace.forget_open_failure();

    // A file of another kind can be tried by its content too.
    let notes = entry_id(&workspace, "docs/notes.txt");
    workspace.open_entry_as_archive(notes, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 0);
    assert!(
        workspace.status.contains("not an archive"),
        "{}",
        workspace.status
    );
    workspace.forget_open_failure();

    // An empty entry holds no archive, and nothing is copied.
    let empty = entry_id(&workspace, "docs/empty.zip");
    workspace.open_entry_as_archive(empty, &context);
    assert!(workspace.current.is_none());
    assert_eq!(workspace.status, "“empty.zip” was not opened.");
    assert!(workspace.error.as_deref().unwrap().contains("empty"));
    assert_eq!(workspace.double_click(empty), DoubleClick::Program);
}

#[test]
fn a_staged_change_turns_open_archive_off_with_the_reason() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"a.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"inner.zip", &inner), (b"top.txt", b"top")]);
    let mut workspace = opened_workspace(&fixture, &context);
    let top = entry_id(&workspace, "top.txt");
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(top),
            name: "renamed.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    assert!(workspace.has_unsaved_changes());
    let inner_id = entry_id(&workspace, "inner.zip");
    let menu = row_menu_for(&mut workspace, inner_id, &context);
    assert_eq!(
        menu_item(&menu, "Open Archive").map(|(_, enabled)| enabled),
        Some(false)
    );
    assert!(!workspace.toolbar_state().can_open_selected_folder);
    // A double-click says why instead of handing the archive elsewhere.
    workspace.open_file(inner_id, &context);
    assert!(workspace.current.is_none());
    assert_eq!(workspace.levels.depth(), 0);
    assert!(
        workspace
            .error
            .as_deref()
            .unwrap()
            .starts_with("Save or revert the staged changes first")
    );
}

#[test]
fn the_private_copy_goes_when_its_level_is_left_or_another_file_opens() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"a.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"release-nested-copy.zip", &inner)]);
    let other = fixture.directory.join("other.zip");
    fs::write(&other, stored_zip(b"other.txt", b"other")).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    let id = entry_id(&workspace, "release-nested-copy.zip");

    workspace.open_entry_as_archive(id, &context);
    finish_job(&mut workspace);
    assert_eq!(copies_named("release-nested-copy").len(), 1);
    let child: Weak<PreparedDocument> = Arc::downgrade(workspace.document.as_ref().unwrap());
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    assert!(child.upgrade().is_none());
    assert!(copies_named("release-nested-copy").is_empty());

    // Forward copies it again; another file releases every level.
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(copies_named("release-nested-copy").len(), 1);
    let parent = Arc::downgrade(&nested::kept_document(&workspace, 0).unwrap());
    workspace.open(other, &context);
    finish_job(&mut workspace);
    assert_eq!(names(&workspace), ["other.txt"]);
    assert_eq!(workspace.levels.depth(), 0);
    assert!(!workspace.toolbar_state().can_go_forward);
    assert!(parent.upgrade().is_none());
    assert!(copies_named("release-nested-copy").is_empty());
}

#[test]
fn file_commands_stay_with_the_file_and_extraction_is_named_after_the_entry() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"a.txt", b"alpha")]);
    // Windows cannot have a colon in a name.
    let fixture = outer_fixture(&[(b"docs/Report: 2026.zip", &inner)]);
    let mut workspace = opened_workspace(&fixture, &context);
    assert!(workspace.can_move_archive());
    let id = entry_id(&workspace, "docs/Report: 2026.zip");
    workspace.open_entry_as_archive(id, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1);
    // Moving, renaming, repairing or forgetting a password would act on
    // the enclosing file, so a child turns them off.
    assert!(!workspace.can_move_archive());
    assert!(!workspace.can_forget_remembered_password());
    let state = workspace.toolbar_state();
    assert!(!state.can_repair && !state.can_rebuild_volumes);
    let snapshot = &workspace.document.as_ref().unwrap().snapshot;
    assert_eq!(
        default_extraction_destination(&nested::extraction_name(snapshot)),
        fixture.directory.join(if cfg!(windows) {
            "Report_ 2026-extracted"
        } else {
            "Report: 2026-extracted"
        })
    );
}

/// Another program replaces `fixture`'s file with one whose inner.zip
/// holds `content` in a.txt.
fn replace_file(fixture: &Fixture, content: &[u8]) {
    let changed = stored_zip_entries(&[(b"a.txt", content)]);
    let staged = fixture.path.with_extension("replacement");
    fs::write(
        &staged,
        stored_zip_entries(&[(b"docs/inner.zip", &changed)]),
    )
    .unwrap();
    fs::rename(&staged, &fixture.path).unwrap();
}

#[test]
fn a_changed_file_under_a_child_reopens_the_file_and_forward_opens_the_chain_again() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"a.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"docs/inner.zip", &inner)]);
    let mut workspace = opened_workspace(&fixture, &context);
    let id = entry_id(&workspace, "docs/inner.zip");
    workspace.open_entry_as_archive(id, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1);

    // The child reads its copy, but a test is of the file's content.
    replace_file(&fixture, b"ALPHA, changed");
    go(&mut workspace, WorkspaceCommand::TestArchive, &context);
    assert!(workspace.source_changed, "{}", workspace.status);
    assert!(workspace.toolbar_state().can_reopen);

    // Reopen opens the file, not the copy, and Forward the child again.
    workspace.reopen(&context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 0);
    assert!(!workspace.source_changed);
    assert_eq!(names(&workspace), ["docs/inner.zip"]);
    assert_eq!(workspace.toolbar_state().title, "fixture.zip");
    assert!(workspace.toolbar_state().can_go_forward);
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(workspace.levels.depth(), 1);
    let a = entry_id(&workspace, "a.txt");
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .entry(a)
            .unwrap()
            .container
            .size,
        Some(14)
    );

    // A change found in a child is the file's: the parent says so, and
    // Forward opens nothing from the old file.
    replace_file(&fixture, b"third");
    go(&mut workspace, WorkspaceCommand::TestArchive, &context);
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    assert_eq!(workspace.levels.depth(), 0);
    assert!(workspace.source_changed);
    workspace.step_history(false, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 0);
    assert!(
        workspace
            .error
            .as_deref()
            .unwrap()
            .contains("changed on disk")
    );

    // A copy made after the file changed is not shown.
    replace_file(&fixture, b"fourth");
    workspace.source_changed = false;
    workspace.error = None;
    workspace.open_entry_as_archive(id, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 0);
    assert!(workspace.source_changed, "{}", workspace.status);
}

/// Another program replaces `fixture`'s file with a ZIP of `entries`.
fn replace_entries(fixture: &Fixture, entries: &[(&[u8], &[u8])]) {
    let staged = fixture.path.with_extension("replacement");
    fs::write(&staged, stored_zip_entries(entries)).unwrap();
    fs::rename(&staged, &fixture.path).unwrap();
}

/// After Reopen, Forward opens the first of two `inner.zip` again only
/// while the file holds it under the same ID as the first of two. A ZIP
/// entry's ID is its record's index: once an entry before them is removed,
/// the ID is the second `inner.zip`, and Forward says the entry is gone
/// rather than open the other archive and its chain (#54).
#[test]
fn forward_after_reopen_does_not_open_the_other_entry_with_the_same_name() {
    let context = egui::Context::default();
    let first = stored_zip_entries(&[
        (b"g.zip", &stored_zip(b"deep.txt", b"deep")),
        (b"first.txt", b"1"),
    ]);
    let second = stored_zip_entries(&[
        (b"g.zip", &stored_zip(b"other.txt", b"other")),
        (b"second.txt", b"2"),
    ]);
    let before: [(&[u8], &[u8]); 5] = [
        (b"a.txt", b"a"),
        (b"b", b"b"),
        (b"c", b"c"),
        (b"inner.zip", &first),
        (b"inner.zip", &second),
    ];
    let fixture = outer_fixture(&before);
    let mut workspace = opened_workspace(&fixture, &context);
    assert_eq!(entry_ids(&workspace, "inner.zip"), [3, 4]);
    let enter_chain = |workspace: &mut ArchiveWorkspace| {
        workspace.open_entry_as_archive(3, &context);
        finish_job(workspace);
        assert_eq!(names(workspace), ["g.zip", "first.txt"]);
        let g = entry_id(workspace, "g.zip");
        workspace.open_entry_as_archive(g, &context);
        finish_job(workspace);
        assert_eq!(names(workspace), ["deep.txt"]);
        go(workspace, WorkspaceCommand::GoBack, &context);
        go(workspace, WorkspaceCommand::GoBack, &context);
        assert_eq!(workspace.levels.depth(), 0);
    };
    enter_chain(&mut workspace);

    // An entry added after both: Forward opens the same chain again.
    let mut appended = before.to_vec();
    appended.push((b"d.txt", b"d"));
    replace_entries(&fixture, &appended);
    workspace.reopen(&context);
    finish_job(&mut workspace);
    assert_eq!(names(&workspace).len(), 6, "{}", workspace.status);
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(names(&workspace), ["g.zip", "first.txt"]);
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(names(&workspace), ["deep.txt"]);
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    go(&mut workspace, WorkspaceCommand::GoBack, &context);

    // a.txt removed: ID 3 is the second inner.zip now.
    replace_entries(&fixture, &before[1..]);
    workspace.reopen(&context);
    finish_job(&mut workspace);
    assert_eq!(names(&workspace).len(), 4, "{}", workspace.status);
    assert!(workspace.toolbar_state().can_go_forward);
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(workspace.levels.depth(), 0);
    assert_eq!(
        workspace.status,
        "“inner.zip” is no longer in this archive."
    );
    assert!(!workspace.toolbar_state().can_go_forward);
}

#[test]
fn info_tells_entries_with_the_same_name_apart() {
    let context = egui::Context::default();
    let first = stored_zip_entries(&[(b"first.txt", b"1")]);
    let second = stored_zip_entries(&[(b"second.txt", b"2")]);
    let fixture = outer_fixture(&[
        (b"dup.zip", &first),
        (b"dup.zip", &second),
        (b"one.zip", &first),
    ]);
    let mut workspace = opened_workspace(&fixture, &context);
    let ids = entry_ids(&workspace, "dup.zip");
    workspace.open_entry_as_archive(ids[1], &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.entry_ordinal_row(),
        Some(("Entry", "2 of 2 named “dup.zip”".into()))
    );
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    let one = entry_id(&workspace, "one.zip");
    workspace.open_entry_as_archive(one, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.entry_ordinal_row(), None);
}

#[test]
fn an_archive_after_other_content_asks_how_to_open_it_and_opens_the_choice() {
    use crate::open_failure::{FailureAction, Pending};
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"a.txt", b"alpha")]);
    let mut picture = b"\x89PNG\r\n\x1a\n".to_vec();
    picture.resize(1024, 7);
    picture.extend_from_slice(&inner);
    let fixture = outer_fixture(&[(b"cover.png", &picture), (b"zip-named.txt", &inner)]);
    let mut workspace = opened_workspace(&fixture, &context);

    // A ZIP under another name opens by its signature.
    let renamed = entry_id(&workspace, "zip-named.txt");
    workspace.open_entry_as_archive(renamed, &context);
    finish_job(&mut workspace);
    assert_eq!(names(&workspace), ["a.txt"]);
    go(&mut workspace, WorkspaceCommand::GoBack, &context);

    let cover = entry_id(&workspace, "cover.png");
    workspace.open_entry_as_archive(cover, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 0);
    assert_eq!(
        workspace.status,
        "“cover.png” in “fixture.zip” has an archive inside it."
    );
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("the Open As alert asks");
    };
    let actions = workspace.failure_actions(&failed);
    let open_as = actions
        .iter()
        .find(|action| matches!(action, FailureAction::OpenAs { index: 0, .. }))
        .cloned()
        .expect("Open as ZIP");
    // An entry is no file to scan, show or complete with a chosen part.
    assert!(actions.iter().all(|action| matches!(
        action,
        FailureAction::OpenAs { .. } | FailureAction::OpenInDefaultApp | FailureAction::OpenAnyway
    )));
    workspace.answer_open_failure(&failed, Some(open_as), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);
    assert_eq!(names(&workspace), ["a.txt"]);
    assert_eq!(workspace.toolbar_state().title, "cover.png");
    // Forward after Back opens the same reading again.
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(names(&workspace), ["a.txt"]);
}

/// The snapshots of an APFS volume are another reading of it, which in a
/// DMG is an archive inside another (#979, #980).
#[test]
fn open_as_reads_the_archive_inside_another_in_its_other_ways() {
    use crate::open_failure::{FailureAction, Pending};
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    let dmg = include_bytes!("../../../../tests/fixtures/disk/apfs-snapshots.dmg");
    fs::write(&fixture.path, dmg).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    let disk = names(&workspace);
    let id = entry_id(&workspace, &disk[0]);
    workspace.open_entry_as_archive(id, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);
    let now = names(&workspace);
    assert!(now.contains(&"Last.txt".to_owned()), "{now:?}");
    workspace.navigate(Some("Docs/".into()), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.folder.as_deref(), Some("Docs/"));

    // The entry cannot open again from a disk image that has changed, so
    // the window does not leave it.
    workspace.source_changed = true;
    assert!(!workspace.toolbar_state().can_open_as);
    go(
        &mut workspace,
        WorkspaceCommand::OpenAsInterpretation("apfs-snapshots@0".into()),
        &context,
    );
    assert_eq!(names(&workspace), now);
    workspace.source_changed = false;
    // The alert names the entry and what it is in.
    assert!(workspace.toolbar_state().can_open_as);
    go(&mut workspace, WorkspaceCommand::OpenAs, &context);
    let Some(Pending::Ask(offer)) = workspace.open_failure.take() else {
        panic!("Open As asks");
    };
    let actions = workspace.failure_actions(&offer);
    let labels: Vec<_> = actions
        .iter()
        .map(|action| match action {
            FailureAction::OpenAs { label, .. } => label.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(labels.len(), 2, "{labels:?}");
    let alert = offer.native_alert(&actions, arcforge_core::settings::Appearance::System);
    let alert = format!("{alert:?}");
    assert!(alert.contains(&format!("“{}” in “", disk[0])), "{alert}");
    let choice = actions
        .iter()
        .zip(&labels)
        .find(|(_, label)| label.contains("APFS"))
        .map(|(action, _)| action.clone())
        .unwrap();
    workspace.answer_open_failure(&offer, Some(choice), &context);
    finish_job(&mut workspace);

    // The list takes the place of the files, at the same level.
    assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);
    assert_eq!(workspace.folder, None);
    let snapshots = names(&workspace);
    assert_eq!(snapshots.len(), 2, "{snapshots:?}");
    let first = entry_id(&workspace, &snapshots[0]);
    workspace.open_entry_as_archive(first, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 2, "{}", workspace.status);
    assert!(names(&workspace).contains(&"Docs/Guide.txt".to_owned()));

    // Back returns to the list and then to the disk image, and Forward
    // opens the list again.
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    assert_eq!(names(&workspace), snapshots);
    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    assert_eq!(names(&workspace), disk);
    go(&mut workspace, WorkspaceCommand::GoForward, &context);
    assert_eq!(names(&workspace), snapshots);

    // The Info card's menu opens a choice at once.
    let menu = format!("{:?}", workspace.open_as_menu());
    assert!(menu.contains("apfs@0"), "{menu}");
    go(
        &mut workspace,
        WorkspaceCommand::OpenAsInterpretation("apfs@0".into()),
        &context,
    );
    assert_eq!(workspace.levels.depth(), 1);
    assert_eq!(names(&workspace), now);
    assert_eq!(fs::read(&fixture.path).unwrap(), dmg.as_slice());
}

/// A reading that does not open leaves the window at the archive around it,
/// with the reason.
#[test]
fn an_inner_open_as_that_fails_stays_at_the_archive_around_it() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    let dmg = include_bytes!("../../../../tests/fixtures/disk/apfs-snapshots.dmg");
    fs::write(&fixture.path, dmg).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    let disk = names(&workspace);
    let id = entry_id(&workspace, &disk[0]);
    workspace.open_entry_as_archive(id, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);

    fs::write(&fixture.path, b"not a disk image any more").unwrap();
    go(
        &mut workspace,
        WorkspaceCommand::OpenAsInterpretation("apfs-snapshots@0".into()),
        &context,
    );
    assert_eq!(workspace.levels.depth(), 0);
    assert_eq!(names(&workspace), disk);
    assert!(
        workspace
            .error
            .as_deref()
            .is_some_and(|error| error.contains("source changed")),
        "{:?}",
        workspace.error
    );
    assert!(workspace.source_changed);
    assert_eq!(workspace.status, format!("“{}” was not opened.", disk[0]),);
}

/// An archive in an AES-encrypted entry of a ZIP (#77) asks for the
/// ZIP's password, which decrypts the copy the child opens from. Cancel
/// opens nothing.
#[test]
fn a_zip_encrypted_entry_opens_after_the_password() {
    use arcforge_core::archive::{
        ArchivePassword, CreateOptions, InputLimits, NewArchiveEncryption, StreamLimits,
        create_archive_encrypted, plan_new_archive_inputs,
    };
    use std::collections::VecDeque;
    use std::sync::Mutex;

    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    let input = fixture.directory.join("secret.zip");
    fs::write(&input, stored_zip_entries(&[(b"a.txt", b"alpha")])).unwrap();
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(
        std::slice::from_ref(&input),
        &InputLimits::from(&StreamLimits::user_started()),
        &cancel,
    )
    .unwrap();
    fs::remove_file(&fixture.path).unwrap();
    create_archive_encrypted(
        &inputs,
        &fixture.path,
        &CreateOptions::default(),
        Some(&NewArchiveEncryption {
            password: ArchivePassword::new("outer-77".into()).unwrap(),
            encrypt_names: false,
        }),
        &StreamLimits::user_started(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    fs::remove_file(&input).unwrap();

    let mut workspace = opened_workspace(&fixture, &context);
    let answers = Arc::new(Mutex::new(VecDeque::from([None, Some("outer-77")])));
    let asked = Arc::new(Mutex::new(0));
    let (queue, count) = (answers.clone(), asked.clone());
    workspace.set_native_password_prompt(Box::new(move |_, _| {
        *count.lock().unwrap() += 1;
        let answer = match queue.lock().unwrap().pop_front().flatten() {
            Some(text) => crate::PasswordAnswer::Typed {
                password: crate::Zeroizing::new(text.to_owned()),
                confirmation: None,
                remember: false,
            },
            None => crate::PasswordAnswer::Cancel,
        };
        Box::pin(std::future::ready(answer))
    }));
    let id = entry_id(&workspace, "secret.zip");
    let menu = row_menu_for(&mut workspace, id, &context);
    assert_eq!(
        menu_item(&menu, "Open Archive").map(|(_, enabled)| enabled),
        Some(true)
    );
    let settle = |workspace: &mut ArchiveWorkspace| {
        for _ in 0..16 {
            finish_job(workspace);
            workspace.service_native_picker(&NoNativeParent, &context);
            if workspace.current.is_none()
                && workspace.password_prompt.is_none()
                && workspace.resume_after_unlock.is_none()
            {
                return;
            }
        }
        panic!("the password prompt did not settle");
    };
    #[cfg(target_os = "macos")]
    let check_private_drag = |workspace: &mut ArchiveWorkspace, entry| {
        workspace.set_native_archive_drag_attached(true);
        assert!(workspace.can_begin_archive_drag());
        let payload = workspace.drag_payload(&RowKey::Entry(entry), 0).unwrap();
        egui::DragAndDrop::set_payload(&context, payload);
        workspace.prepare_drag_file_urls(&context);
        assert!(
            !workspace.drag_file_urls.started(),
            "no speculative decrypted copy"
        );
        egui::DragAndDrop::clear_payload(&context);
    };
    #[cfg(target_os = "macos")]
    check_private_drag(&mut workspace, id);

    workspace.open_entry_as_archive(id, &context);
    settle(&mut workspace);
    assert_eq!(*asked.lock().unwrap(), 1);
    assert_eq!(workspace.levels.depth(), 0, "{}", workspace.status);

    workspace.open_entry_as_archive(id, &context);
    settle(&mut workspace);
    assert_eq!(*asked.lock().unwrap(), 2);
    assert_eq!(workspace.levels.depth(), 1, "{:?}", workspace.error);
    assert_eq!(names(&workspace), ["a.txt"]);
    #[cfg(target_os = "macos")]
    {
        let child = entry_id(&workspace, "a.txt");
        let archive = &workspace.document.as_ref().unwrap().snapshot;
        assert!(archive.inside_encrypted_layer());
        assert!(!archive.entry(child).unwrap().encrypted);
        check_private_drag(&mut workspace, child);

        let opened = workspace.document.clone().unwrap();
        workspace.set_native_toolbar_attached(true);
        workspace.set_native_inspector_in_titlebar(false);
        let size = egui::vec2(1092.0, 666.0);
        workspace.clear_selection();
        native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
        let overview = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
        assert!(
            painted_text_rect(&overview, "Read-only archive").is_some(),
            "{:?}",
            painted_texts(&overview)
        );
        assert!(painted_text_rect(&overview, "Back to fixture.zip").is_some());
        let state = workspace.toolbar_state();
        assert!(state.can_go_back && state.can_test && state.can_extract_all);
        assert!(state.can_export_listing);
        assert!(!state.can_add && !state.can_new_folder && !state.can_edit_comment);
        assert!(!state.can_save && !state.can_save_as && !state.can_toggle_direct_mode);
        select(&mut workspace, child, &context);
        let state = workspace.toolbar_state();
        assert!(
            state.can_extract_selected && state.can_preview && state.can_export_listing_selection
        );
        assert!(!state.can_delete && !state.can_move && !state.can_rename);
        assert_eq!(workspace.hashable_selection(), Some(child));
        workspace.start_entry_hash(child, &context);
        finish_job(&mut workspace);
        assert_eq!(
            workspace.entry_hash(child).unwrap().sha256.as_deref(),
            Some("8ed3f6ad685b959ead7022518e1af76cd816f8e8ec7ccdda1ed4018e8f2223f8")
        );
        go(&mut workspace, WorkspaceCommand::GoBack, &context);
        assert_eq!(shown(&workspace), (None, Some(id), vec![id]));
        assert!(workspace.toolbar_state().can_go_forward);
        answers.lock().unwrap().push_back(Some("outer-77"));
        workspace.dispatch_command(WorkspaceCommand::GoForward, &context);
        settle(&mut workspace);
        assert_eq!(workspace.levels.depth(), 1);
        let reopened = workspace.document.as_ref().unwrap();
        assert!(!Arc::ptr_eq(&opened, reopened));
        assert!(!Arc::ptr_eq(&opened.source, &reopened.source));
        assert!(reopened.snapshot.inside_encrypted_layer());
        assert_eq!(names(&workspace), ["a.txt"]);
        assert!(!workspace.toolbar_state().can_add);

        workspace.clear_selection();
        let overview = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
        let (link, clip) = painted_text_rect(&overview, "Back to fixture.zip").unwrap();
        assert!(clip.contains_rect(link));
        click_workspace(
            &context,
            &mut workspace,
            size,
            link.center(),
            egui::PointerButton::Primary,
            3,
        );
        assert_eq!(workspace.levels.depth(), 0);
        assert_eq!(shown(&workspace), (None, Some(id), vec![id]));
        assert!(workspace.toolbar_state().can_go_forward);
    }
}

/// Scenes 115 to 117 reach their ready state with a real copy, held part
/// way, so a native capture run only has to add the pixels (#54).
#[cfg(feature = "native-capture")]
#[test]
fn the_nested_capture_scenes_hold_the_copy_open_the_child_and_return() {
    use crate::filesystem::FilesystemBrowser;
    use crate::native_capture::{ReadyScene, Scene};

    let samples: Vec<u8> = (0..6 * 1024 * 1024_u32)
        .map(|index| (index.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    let first = stored_zip_entries(&[
        (b"About.txt", b"Field notes, release 1.0.\n"),
        (b"Notes/Readings.csv", b"time,depth\n09:00,4.2\n"),
        (b"Notes/Station log.txt", b"09:00 Calm sea.\n"),
        (b"Data/samples.bin", &samples),
    ]);
    let second = stored_zip_entries(&[(b"About.txt", b"Field notes, release 1.1.\n")]);
    let folder = Fixture::new(b"unused.txt");
    let fixture = folder.directory.join("Project files.zip");
    let bytes = stored_zip_entries(&[
        (b"README.txt", b"Project files.\n"),
        (b"Documents/Plan.txt", b"Survey the bay.\n"),
        (b"Releases/Field Notes 1.0.zip", &first),
        (b"Releases/Field Notes 1.1.zip", &second),
    ]);
    fs::write(&fixture, &bytes).unwrap();
    let saved_copy = folder.directory.join("workspace-editor-saved.zip");

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        filesystem: Some(FilesystemBrowser::without_platform_places(context.clone()).unwrap()),
        filesystem_initialized: true,
        ..ArchiveWorkspace::default()
    };
    let mut frame = 0;
    let mut ready = |workspace: &mut ArchiveWorkspace, scene: Scene| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            native_workspace_frame(
                &context,
                workspace,
                egui::vec2(1280.0, 800.0),
                frame,
                Vec::new(),
            );
            frame += 1;
            let prepared = workspace
                .prepare_native_capture(scene, &context, &saved_copy)
                .unwrap_or_else(|_| panic!("failed to prepare capture {}", scene.name()));
            if let Some(ReadyScene::Nested(ready)) = prepared {
                return ready;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{} did not become ready",
                scene.name()
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };

    // Scene 115: the parent on screen, Releases shown with the inner ZIP
    // selected, while its copy is held part way.
    let progress = ready(&mut workspace, Scene::NestedOpenProgress);
    assert_eq!(progress.file_name, "Project files.zip");
    assert_eq!(progress.depth, 0);
    assert!(progress.opening && progress.error.is_none());
    let (copied, total) = progress.copied.unwrap();
    assert_eq!(total, first.len() as u64);
    assert!((1..total).contains(&copied), "{copied} of {total}");
    assert_eq!(
        progress.status,
        format!(
            "Copying the archive to a private file… {} ({}%)",
            crate::bytes_progress(copied, total),
            copied * 100 / total
        )
    );
    assert_eq!(progress.folder.as_deref(), Some("Releases/"));
    assert_eq!(
        progress.selected_entry.as_deref(),
        Some("Releases/Field Notes 1.0.zip")
    );
    assert_eq!(
        progress.path,
        ["Project files.zip", "Releases", "Field Notes 1.0.zip"]
    );
    assert!(workspace.toolbar_state().can_cancel);

    // Scene 116: the child in its Notes folder, with Info.
    let child = ready(&mut workspace, Scene::NestedArchive);
    assert_eq!(child.depth, 1);
    assert_ne!(child.snapshot_id, progress.snapshot_id);
    assert!(!child.opening && child.error.is_none());
    assert_eq!(child.title, "Field Notes 1.0.zip");
    assert_eq!(child.subtitle, "in Project files.zip › Releases");
    assert_eq!(
        child.window_title,
        title_chain(&["Field Notes 1.0.zip", "Project files.zip", "ArcForge"])
    );
    assert_eq!(
        child.path,
        [
            "Project files.zip",
            "Releases",
            "Field Notes 1.0.zip",
            "Notes"
        ]
    );
    assert_eq!(child.selected_entry, None);
    assert_eq!(child.inspector_tab, 1);
    assert_eq!(
        child.inside.as_deref(),
        Some("Project files.zip › Releases/Field Notes 1.0.zip")
    );
    assert!(child.read_only.is_none());
    assert!(child.can_edit);
    assert!(child.can_go_back && !child.can_go_forward);
    let mut rows = child.visible_rows.clone();
    rows.sort();
    assert_eq!(rows, ["Notes/Readings.csv", "Notes/Station log.txt"]);

    // Scene 117: Back twice returns to the parent's own snapshot, in
    // Releases with the entry selected and its File tab.
    let back = ready(&mut workspace, Scene::NestedReturn);
    assert_eq!(back.depth, 0);
    assert_eq!(back.snapshot_id, progress.snapshot_id);
    assert_eq!(back.folder.as_deref(), Some("Releases/"));
    assert_eq!(
        back.selected_entry.as_deref(),
        Some("Releases/Field Notes 1.0.zip")
    );
    assert_eq!(back.inspector_tab, 0);
    assert!(back.can_go_forward);
    assert_eq!(
        (back.title.as_str(), back.subtitle.as_str()),
        ("Project files.zip", "")
    );
    assert!(copies_named("Field Notes 1.0").is_empty());
    assert_eq!(fs::read(&fixture).unwrap(), bytes);

    let staged = ready(&mut workspace, Scene::NestedStaged);
    assert_eq!(staged.snapshot_id, progress.snapshot_id);
    assert!(staged.staged_inner && workspace.has_unsaved_changes());
    assert!(fixture.with_file_name("Field Notes edited.zip").is_file());
    assert!(!fixture.with_file_name("Project files edited.zip").exists());
    assert_eq!(fs::read(&fixture).unwrap(), bytes);
    let published = ready(&mut workspace, Scene::NestedParentSaved);
    assert_eq!(published.title, "Project files edited.zip");
    assert_ne!(published.snapshot_id, progress.snapshot_id);
    assert!(!published.staged_inner && !workspace.has_unsaved_changes());
    assert!(fixture.with_file_name("Project files edited.zip").is_file());
    assert_eq!(fs::read(&fixture).unwrap(), bytes);
}

/// Stop on an archive that is being copied out of its parent leaves the copy
/// to the canceled open, which removes it when it returns, also when another
/// archive was opened in the meantime (#562).
#[test]
fn a_canceled_open_removes_its_copy_after_the_next_archive_opened() {
    let inner = stored_zip(b"inside.txt", &vec![b'x'; 8 * 1024 * 1024]);
    let fixture = outer_fixture(&[(b"abandoned-copy.zip", &inner)]);
    let next = fixture.directory.join("next.zip");
    fs::write(&next, stored_zip(b"next.txt", b"next")).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let id = entry_id(&workspace, "abandoned-copy.zip");
    select(&mut workspace, id, &context);
    let hold = jobs::open_hold::arm_copy(&fixture.path, "abandoned-copy.zip");
    workspace.open_file(id, &context);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let pause = || {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    while hold.held().is_none() {
        pause();
    }
    workspace.poll();
    assert_eq!(copies_named("abandoned-copy").len(), 1);
    workspace.cancel();

    workspace.open(next, &context);
    finish_job(&mut workspace);
    assert_eq!(names(&workspace), ["next.txt"]);
    assert_eq!(copies_named("abandoned-copy").len(), 1);

    hold.release();
    while !copies_named("abandoned-copy").is_empty() {
        pause();
    }
    workspace.poll();
    assert_eq!(names(&workspace), ["next.txt"]);
}

fn finish_nested_test_save(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while workspace.current.is_some() {
        workspace.poll();
        if workspace.save_review.is_some() {
            workspace.answer_save_review(NativeAlertAnswer::Action(0), context);
        }
        assert!(std::time::Instant::now() < deadline, "save did not finish");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_nested_save_applies_the_new_visibility_to_the_parent() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"README.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b".inner.zip", &inner), (b"Public.txt", b"beta")]);
    let original = fs::read(&fixture.path).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, &context);
    finish_job(&mut workspace);
    let id = entry_id(&workspace, ".inner.zip");
    workspace.open_file(id, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1);
    workspace.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, &context);
    finish_job(&mut workspace);
    workspace.edit(EditAction::Comment("Revised".into()), &context);
    finish_job(&mut workspace);
    workspace.start_save_as(fixture.directory.join("edited.zip"), &context);
    finish_nested_test_save(&mut workspace, &context);
    workspace.poll_background(&context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 0, "{:?}", workspace.error);
    assert!(!workspace.hidden_files_shown());
    assert_eq!(workspace.rows.len(), 1);
    assert_eq!(workspace.selection_count(), 0);
    assert!(workspace.preview.is_none());
    assert!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .edits
            .files()
            .replaced
            .contains_key(&id)
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn saving_a_child_stages_only_its_parent_entry_until_the_parent_is_saved() {
    let context = egui::Context::default();
    let first = stored_zip_entries(&[(b"first.txt", b"alpha")]);
    let second = stored_zip_entries(&[(b"second.txt", b"beta")]);
    let fixture = outer_fixture(&[(b"inner.zip", &first), (b"inner.zip", &second)]);
    let original = fs::read(&fixture.path).unwrap();
    let saved_child = fixture.directory.join("inner edited.zip");
    let mut workspace = opened_workspace(&fixture, &context);
    let ids = entry_ids(&workspace, "inner.zip");
    workspace.open_file(ids[1], &context);
    finish_job(&mut workspace);
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(entry_id(&workspace, "second.txt")),
            name: "revised.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    assert!(
        workspace.toolbar_state().can_save_as,
        "{:?}",
        workspace.error
    );

    go(&mut workspace, WorkspaceCommand::GoBack, &context);
    assert_eq!(workspace.levels.depth(), 1);
    assert!(workspace.has_unsaved_changes());

    workspace.start_save_as(saved_child.clone(), &context);
    finish_nested_test_save(&mut workspace, &context);
    assert_eq!(workspace.levels.depth(), 0, "{:?}", workspace.error);
    assert_eq!(workspace.selected, Some(ids[1]));
    let parent = workspace.document.as_ref().unwrap();
    assert_eq!(
        parent
            .edits
            .files()
            .replaced
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        [ids[1]]
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert!(saved_child.is_file());
    assert!(workspace.toolbar_state().can_save);

    // Cancel a parent Save As at the final replacement question. The
    // verified child remains available for a retry, even when both parent
    // records have exactly the same displayed filename.
    let other = fixture.directory.join("previous.zip");
    fs::write(&other, &original).unwrap();
    let child_bytes = fs::read(&saved_child).unwrap();
    workspace.start_save_as(other.clone(), &context);
    wait_for_save_review(&mut workspace);
    workspace.answer_save_review(NativeAlertAnswer::Cancel, &context);
    finish_job(&mut workspace);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_eq!(fs::read(other).unwrap(), original);
    assert_eq!(fs::read(&saved_child).unwrap(), child_bytes);
    assert_eq!(workspace.levels.depth(), 0);
    assert_eq!(workspace.selected, Some(ids[1]));
    assert!(workspace.has_staged_edits());
    assert!(workspace.toolbar_state().can_save);

    workspace.save(&context);
    finish_nested_test_save(&mut workspace, &context);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!workspace.has_unsaved_changes());

    let saved = fixture.document();
    let mut stream = arcforge_core::archive::begin_stream(
        &saved.snapshot,
        &arcforge_core::archive::StreamLimits::user_started(),
        &CancellationToken::new(),
    )
    .unwrap();
    stream.preflight_entries(&mut ids.iter().copied()).unwrap();
    for (id, expected) in [(ids[0], first), (ids[1], fs::read(saved_child).unwrap())] {
        let mut bytes = Vec::new();
        stream.copy_entry(id, &mut bytes, &mut |_| {}).unwrap();
        assert_eq!(bytes, expected);
    }
    stream.finish().unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn a_nested_save_restores_the_parent_row_at_its_scrolled_position() {
    let context = egui::Context::default();
    configure_style(&context);
    let inner = stored_zip_entries(&[(b"first.txt", b"alpha")]);
    let names: Vec<_> = (0..96).map(|i| format!("Docs/Survey {i:02}.zip")).collect();
    let entries: Vec<_> = names
        .iter()
        .map(|name| (name.as_bytes(), inner.as_slice()))
        .collect();
    let fixture = outer_fixture(&entries);
    let original = fs::read(&fixture.path).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.toggle_folder("Docs/".into(), &context);
    finish_job(&mut workspace);
    let id = entry_id(&workspace, &names[61]);
    select(&mut workspace, id, &context);
    let mut tick = 0;
    let mut draw = |workspace: &mut ArchiveWorkspace| {
        tick += 1;
        native_workspace_frame(&context, workspace, egui::vec2(1280.0, 480.0), tick, vec![])
    };
    // Reveal a different neighboring row so that simply scrolling the
    // selection into view would leave it at the wrong vertical position.
    workspace.reveal_keyboard_row = Some(57);
    for _ in 0..4 {
        draw(&mut workspace);
    }
    let before = workspace.visible_rows.clone();
    assert!(before.start > 0 && before.contains(&62), "{before:?}");
    let y = painted_text_rect(&draw(&mut workspace), "Survey 61.zip")
        .unwrap()
        .0
        .center()
        .y;
    workspace.open_file(id, &context);
    finish_job(&mut workspace);
    for _ in 0..4 {
        draw(&mut workspace);
    }
    assert_eq!(workspace.visible_rows, 0..1);
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(entry_id(&workspace, "first.txt")),
            name: "revised.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    let copy = fixture.directory.join("Revised.zip");
    workspace.start_save_as(copy.clone(), &context);
    finish_nested_test_save(&mut workspace, &context);
    assert_eq!(workspace.levels.depth(), 0, "{:?}", workspace.error);
    for _ in 0..4 {
        draw(&mut workspace);
    }
    assert!(workspace.expanded_folders.contains("Docs/"));
    assert_eq!(workspace.selected, Some(id));
    // The staged document can show fewer rows at the bottom. The first
    // visible row and the selected member's offset must stay put.
    assert_eq!(workspace.visible_rows.start, before.start);
    assert!(workspace.visible_rows.contains(&62));
    let restored = painted_text_rect(&draw(&mut workspace), "Survey 61.zip")
        .unwrap()
        .0
        .center()
        .y;
    assert_eq!(restored, y);
    assert!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .edits
            .files()
            .replaced
            .contains_key(&id)
    );
    let saved = fs::read(&copy).unwrap();
    go(&mut workspace, WorkspaceCommand::Undo, &context);
    assert!(!workspace.has_staged_edits());
    assert_eq!(fs::read(copy).unwrap(), saved);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn saving_a_deep_edit_requires_a_separate_save_at_every_enclosing_level() {
    let context = egui::Context::default();
    let leaf = stored_zip_entries(&[(b"old.txt", b"edited payload"), (b"keep.txt", b"sibling")]);
    let middle = stored_zip_entries(&[(b"leaf.zip", &leaf), (b"keep.txt", b"middle")]);
    let container = stored_zip_entries(&[(b"middle.zip", &middle), (b"keep.txt", b"container")]);
    let fixture = outer_fixture(&[(b"container.zip", &container), (b"keep.txt", b"outer")]);
    let original = fs::read(&fixture.path).unwrap();
    let published_leaf = fixture.directory.join("edited leaf.zip");
    let published_middle = fixture.directory.join("edited middle.zip");
    let published_container = fixture.directory.join("edited container.zip");
    let published_outer = fixture.directory.join("edited outer.zip");
    let mut workspace = opened_workspace(&fixture, &context);

    for name in ["container.zip", "middle.zip", "leaf.zip"] {
        workspace.open_file(entry_id(&workspace, name), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{name}: {:?}", workspace.error);
    }
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(entry_id(&workspace, "old.txt")),
            name: "new.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 3);

    for (depth, entry, path) in [
        (2, "leaf.zip", &published_leaf),
        (1, "middle.zip", &published_middle),
        (0, "container.zip", &published_container),
    ] {
        assert!(workspace.has_unsaved_changes());
        assert!(!path.exists());
        if depth == 1 {
            // Cancel the middle archive's Save panel after the leaf is
            // already published, then retry from the same staged replacement.
            workspace.save(&context);
            let purpose = workspace
                .native_picker_request
                .take()
                .expect("Save As picker");
            workspace.native_picker = Some(PendingNativePicker {
                generation: workspace.generation,
                purpose,
                future: Box::pin(std::future::ready(Ok(None))),
                waker: Waker::from(Arc::new(PickerRepaint(context.clone()))),
            });
            workspace.poll_native_picker(&context);
            assert_eq!(workspace.levels.depth(), depth + 1);
            assert!(workspace.has_unsaved_changes());
            assert!(published_leaf.is_file());
            assert!(!path.exists());
            assert_eq!(fs::read(&fixture.path).unwrap(), original);
        }
        workspace.start_save_as(path.clone(), &context);
        finish_nested_test_save(&mut workspace, &context);
        assert!(workspace.error.is_none(), "{entry}: {:?}", workspace.error);
        assert_eq!(workspace.levels.depth(), depth);
        let selected = entry_id(&workspace, entry);
        assert_eq!(workspace.selected, Some(selected));
        let parent = workspace.document.as_ref().unwrap();
        assert_eq!(
            parent
                .edits
                .files()
                .replaced
                .keys()
                .copied()
                .collect::<Vec<_>>(),
            [selected]
        );
        assert!(path.is_file());
        assert!(!published_outer.exists());
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
    }

    workspace.start_save_as(published_outer.clone(), &context);
    finish_nested_test_save(&mut workspace, &context);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!workspace.has_unsaved_changes());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    drop(workspace);

    // Reopen only the published outer archive, after the original workspace
    // and its private copies were dropped. Each replacement must contain
    // exactly the separately saved child and keep its enclosing sibling.
    let mut restarted = ArchiveWorkspace::default();
    restarted.open(published_outer, &context);
    finish_job(&mut restarted);
    let cancel = CancellationToken::new();
    for (entry, sibling, path) in [
        ("container.zip", &b"outer"[..], published_container),
        ("middle.zip", &b"container"[..], published_middle),
        ("leaf.zip", &b"middle"[..], published_leaf),
    ] {
        assert!(restarted.error.is_none(), "{:?}", restarted.error);
        let document = restarted.document.as_ref().unwrap();
        let id = entry_id(&restarted, entry);
        for (entry_id, expected) in [
            (id, fs::read(path).unwrap()),
            (entry_id(&restarted, "keep.txt"), sibling.to_vec()),
        ] {
            let payload = arcforge_core::archive::preview_entry_payload(
                &document.snapshot,
                entry_id,
                &arcforge_core::archive::ArchiveLimits::user_started(),
                &cancel,
            )
            .unwrap();
            assert!(payload.crc32_verified);
            assert_eq!(*payload.bytes, expected);
        }
        restarted.open_file(id, &context);
        finish_job(&mut restarted);
    }
    assert_eq!(names(&restarted), ["new.txt", "keep.txt"]);
    let leaf = restarted.document.as_ref().unwrap();
    let edit = arcforge_core::archive::preview_entry_payload(
        &leaf.snapshot,
        entry_id(&restarted, "new.txt"),
        &arcforge_core::archive::ArchiveLimits::user_started(),
        &cancel,
    )
    .unwrap();
    assert!(edit.crc32_verified);
    assert_eq!(*edit.bytes, b"edited payload");
}

#[test]
fn a_changed_parent_leaves_the_edited_child_in_a_file_that_reopens() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"before.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"inner.zip", &inner)]);
    let copy = fixture.directory.join("inner edited.zip");
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.open_file(entry_id(&workspace, "inner.zip"), &context);
    finish_job(&mut workspace);
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(entry_id(&workspace, "before.txt")),
            name: "after.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    let modified = stored_zip_entries(&[(b"different.txt", b"new parent")]);
    let replacement = fixture.directory.join("replacement.zip");
    fs::write(&replacement, &modified).unwrap();
    fs::rename(&fixture.path, fixture.directory.join("previous.zip")).unwrap();
    fs::rename(replacement, &fixture.path).unwrap();

    workspace.start_save_as(copy.clone(), &context);
    finish_nested_test_save(&mut workspace, &context);
    assert_eq!(workspace.levels.depth(), 1);
    assert!(workspace.has_unsaved_changes());
    assert!(workspace.error.as_deref().is_some_and(|text| {
        text.contains("Could not update the enclosing archive") && text.contains("inner edited.zip")
    }));
    assert_eq!(fs::read(&fixture.path).unwrap(), modified);
    assert!(workspace.source_changed);
    assert!(workspace.toolbar_state().can_save_as);

    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    assert!(matches!(
        workspace
            .transition
            .as_ref()
            .and_then(|pending| pending.prompt()),
        Some(lifecycle::Prompt::Revert {
            source_changed: true
        })
    ));
    workspace.answer_transition(lifecycle::Decision::Cancel, &context);
    assert!(workspace.has_unsaved_changes());
    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    workspace.answer_transition(lifecycle::Decision::Proceed, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 0);
    assert_eq!(names(&workspace), ["different.txt"]);
    drop(workspace);

    let mut restarted = ArchiveWorkspace::default();
    restarted.open(copy, &context);
    finish_job(&mut restarted);
    assert!(restarted.error.is_none(), "{:?}", restarted.error);
    assert_eq!(names(&restarted), ["after.txt"]);
}

#[test]
fn a_child_save_refuses_an_existing_destination_and_keeps_staged_edits() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"before.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"inner.zip", &inner)]);
    let original = fs::read(&fixture.path).unwrap();
    let copy = fixture.directory.join("occupied.zip");
    fs::write(&copy, b"another file").unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.open_file(entry_id(&workspace, "inner.zip"), &context);
    finish_job(&mut workspace);
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(entry_id(&workspace, "before.txt")),
            name: "after.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);

    workspace.start_save_as(copy.clone(), &context);
    finish_nested_test_save(&mut workspace, &context);
    assert_eq!(workspace.levels.depth(), 1);
    assert!(workspace.error.is_some());
    assert!(workspace.has_unsaved_changes());
    assert_eq!(fs::read(&copy).unwrap(), b"another file");
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn closing_a_dirty_child_can_save_it_and_leave_the_parent_open_with_the_replacement() {
    let context = egui::Context::default();
    let inner = stored_zip_entries(&[(b"before.txt", b"alpha")]);
    let fixture = outer_fixture(&[(b"inner.zip", &inner)]);
    let copy = fixture.directory.join("inner edited.zip");
    let original = fs::read(&fixture.path).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.open_file(entry_id(&workspace, "inner.zip"), &context);
    finish_job(&mut workspace);
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(entry_id(&workspace, "before.txt")),
            name: "after.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);

    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    assert!(matches!(
        workspace
            .transition
            .as_ref()
            .and_then(|pending| pending.prompt()),
        Some(lifecycle::Prompt::SaveChanges)
    ));
    #[cfg(feature = "native-capture")]
    assert!(
        workspace
            .transition_alert()
            .unwrap()
            .question
            .contains("inner.zip"),
        "the alert names the current child"
    );
    workspace.answer_transition(lifecycle::Decision::Cancel, &context);
    assert_eq!(workspace.levels.depth(), 1);
    assert!(workspace.has_unsaved_changes());

    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    workspace.answer_transition(lifecycle::Decision::Save, &context);
    let purpose = workspace
        .native_picker_request
        .take()
        .expect("Save As picker");
    workspace.native_picker = Some(PendingNativePicker {
        generation: workspace.generation,
        purpose,
        future: Box::pin(std::future::ready(Ok(Some(crate::Picked::paths(vec![
            copy.clone(),
        ]))))),
        waker: Waker::from(Arc::new(PickerRepaint(context.clone()))),
    });
    workspace.poll_native_picker(&context);
    finish_nested_test_save(&mut workspace, &context);
    workspace.resume_transition(&context);
    assert_eq!(workspace.levels.depth(), 0, "{:?}", workspace.error);
    assert!(workspace.has_unsaved_changes());
    assert!(workspace.transition.is_none());
    assert!(workspace.toolbar_state().can_save);
    assert!(copy.exists());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    go(&mut workspace, WorkspaceCommand::Undo, &context);
    assert!(!workspace.has_unsaved_changes());
    assert!(copy.exists());
}
