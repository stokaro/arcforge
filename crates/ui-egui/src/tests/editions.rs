//! What the free macOS edition (#784) leaves out, and that nothing reaches
//! it another way. `tests/commands.rs` has the edition of each command and
//! `tests/unpacker.rs` ArcForge Unpacker Free.

use arcforge_core::BuildVariant;
use arcforge_core::archive::preset::PresetKind;

use super::drag_targets::Frames;
use super::*;
use crate::WorkspaceCommand as C;
use crate::edits::EditAction;
use crate::row_menu::MenuEntry;

const SIZE: egui::Vec2 = egui::vec2(1300.0, 780.0);

fn free() -> ArchiveWorkspace {
    ArchiveWorkspace {
        edition: BuildVariant::Free,
        ..ArchiveWorkspace::default()
    }
}

fn opened(path: &std::path::Path, context: &egui::Context) -> ArchiveWorkspace {
    let mut workspace = free();
    workspace.open(path.to_owned(), context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    workspace
}

/// The ZIP of `moving_workspace` in the free edition.
fn opened_zip(fixture: &Fixture, context: &egui::Context) -> ArchiveWorkspace {
    drop(moving_workspace(fixture, context));
    opened(&fixture.path, context)
}

fn run(workspace: &mut ArchiveWorkspace, command: C, context: &egui::Context) {
    workspace.dispatch_command(command, context);
    finish_job(workspace);
}

/// RAR and 7z archives that the full edition can change.
fn archives_it_only_reads(fixture: &Fixture) -> [PathBuf; 2] {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let rar = fixture.directory.join("fixture.rar");
    fs::copy(fixtures.join("rars/rar50/multifile.rar"), &rar).unwrap();
    let hex = fs::read_to_string(fixtures.join("7zip-26.06-stored.hex")).unwrap();
    let digits: Vec<u8> = hex.bytes().filter(u8::is_ascii_hexdigit).collect();
    let bytes: Vec<u8> = digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    let sevenz = fixture.directory.join("fixture.7z");
    fs::write(&sevenz, bytes).unwrap();
    [rar, sevenz]
}

#[test]
fn a_rar_and_a_7z_open_read_only_and_nothing_changes_them() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    for path in archives_it_only_reads(&fixture) {
        let before = fs::read(&path).unwrap();
        let mut full = ArchiveWorkspace::default();
        full.open(path.clone(), &context);
        finish_job(&mut full);
        full.select_row(0, egui::Modifiers::NONE);
        assert!(full.toolbar_state().can_delete, "{}", path.display());

        let mut workspace = opened(&path, &context);
        workspace.select_row(0, egui::Modifiers::NONE);
        let reason = crate::unavailable_reasons(
            workspace.document.as_ref().unwrap().snapshot.capabilities(),
        );
        let [reason] = &reason[..] else {
            panic!("{reason:?}");
        };
        assert!(
            reason.starts_with("This edition of ArcForge reads"),
            "{reason}"
        );
        let state = workspace.toolbar_state();
        assert!(state.can_extract_all && state.can_extract_selected && state.can_test);
        assert!(!state.can_delete && !state.can_add && !state.can_new_folder);
        assert!(!state.can_rename && !state.can_move);
        assert!(!state.can_save && !state.can_save_as && !state.can_undo);

        for command in [
            C::DeleteSelected,
            C::RenameSelected,
            C::NewFolder,
            C::Copy,
            C::Paste,
            C::AddFiles(UpdateMode::AddReplace),
            C::AddFolder(UpdateMode::Synchronize),
            C::Undo,
            C::Redo,
            C::Save,
            C::SaveAs,
        ] {
            run(&mut workspace, command.clone(), &context);
            assert!(!workspace.has_staged_edits(), "{command:?}");
            assert!(workspace.native_picker_request.is_none(), "{command:?}");
        }
        // The worker refuses what no command of the window asks for.
        workspace.edit(
            EditAction::Delete {
                ids: BTreeSet::from([0]),
                folders: BTreeSet::new(),
                staged: BTreeSet::new(),
            },
            &context,
        );
        if workspace.current.is_some() {
            finish_job(&mut workspace);
        }
        assert!(!workspace.has_staged_edits());
        let error = workspace.error.take().expect("a reason");
        assert!(error.contains("This edition of ArcForge"), "{error}");
        workspace.start_save_as(fixture.directory.join("copy.out"), &context);
        if workspace.current.is_some() {
            finish_job(&mut workspace);
        }
        assert!(!fixture.directory.join("copy.out").exists());
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}

/// Files dropped on an archive the edition only reads are not added.
#[test]
fn a_drop_on_an_archive_it_only_reads_adds_nothing() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let [rar, _] = archives_it_only_reads(&fixture);
    let note = fixture.directory.join("note.txt");
    fs::write(&note, b"note").unwrap();
    let mut workspace = opened(&rar, &context);
    super::disk_drop::drop_from_disk(&mut workspace, &context, [note]);
    assert!(workspace.add_review.is_none());
    assert!(!workspace.has_staged_edits());
}

#[test]
fn a_zip_keeps_delete_undo_new_folder_and_save() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_zip(&fixture, &context);
    let reasons =
        crate::unavailable_reasons(workspace.document.as_ref().unwrap().snapshot.capabilities());
    assert!(reasons.is_empty(), "nothing is said to be off: {reasons:?}");
    select_entry(&mut workspace, "notes.txt");
    let state = workspace.toolbar_state();
    assert!(state.can_delete && state.can_add && state.can_new_folder);
    assert!(!state.can_rename && !state.can_move);
    run(&mut workspace, C::DeleteSelected, &context);
    run(&mut workspace, C::Undo, &context);
    assert!(!workspace.has_staged_edits());
    run(&mut workspace, C::Redo, &context);
    run(&mut workspace, C::Save, &context);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!entry_names(&workspace).contains(&"notes.txt".to_owned()));
    // The saved document is still the free edition's.
    let saved = workspace.document.as_ref().unwrap().snapshot.capabilities();
    assert!(saved.supports(ArchiveCapability::Delete));
    assert!(!saved.supports(ArchiveCapability::Rename));
}

/// The name of a folder is typed when it is created and is one step with it.
#[test]
fn a_new_folder_is_named_once_in_the_same_undo_step() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_zip(&fixture, &context);
    run(&mut workspace, C::NewFolder, &context);
    let created = workspace.created_folder.take().expect("a created folder");
    workspace.name_created_folder(&created, &context);
    let mut editor = workspace.inline_rename.take().expect("the name editor");
    editor.text = "Reports".into();
    workspace.inline_rename = Some(editor);
    workspace.finish_inline_rename(&context, true);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let folders = |workspace: &ArchiveWorkspace| -> Vec<String> {
        let document = workspace.document.as_ref().unwrap();
        let folders = document.edits.new_folders();
        folders.iter().map(ToString::to_string).collect()
    };
    assert_eq!(folders(&workspace), ["Reports/"]);
    assert_eq!(
        workspace.selected_folders,
        BTreeSet::from(["Reports/".to_owned()])
    );
    assert!(!workspace.toolbar_state().can_rename);
    run(&mut workspace, C::RenameSelected, &context);
    assert!(workspace.inline_rename.is_none());
    run(&mut workspace, C::Undo, &context);
    assert!(folders(&workspace).is_empty() && !workspace.has_staged_edits());
    run(&mut workspace, C::Redo, &context);
    assert_eq!(folders(&workspace), ["Reports/"]);
}

/// A plain drag would move the entry. The copy modifier still adds one.
#[test]
fn dragging_inside_the_archive_moves_nothing() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_zip(&fixture, &context);
    let mut frames = Frames::new(&context, SIZE);
    let source = frames.row(&mut workspace, "notes.txt");
    let archive = frames.row(&mut workspace, "Archive");
    frames.drag(&mut workspace, source, archive);
    let output = frames.send(&mut workspace, vec![egui::Event::PointerMoved(archive)]);
    assert!(painted_text_rect(&output, "Move 1 item").is_none());
    frames.release(&mut workspace, archive);
    assert!(!workspace.has_staged_edits(), "{}", workspace.status);

    frames.modifiers = if cfg!(target_os = "macos") {
        egui::Modifiers::ALT
    } else {
        egui::Modifiers::CTRL
    };
    frames.drag(&mut workspace, source, archive);
    frames.release(&mut workspace, archive);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .edits
            .files()
            .copied
            .len(),
        1
    );
}

#[test]
fn cut_and_the_rename_key_do_nothing_to_entries() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_zip(&fixture, &context);
    let mut frames = Frames::new(&context, SIZE);
    frames.send(&mut workspace, vec![]);
    select_entry(&mut workspace, "notes.txt");
    frames.send(&mut workspace, vec![]);
    for key in [egui::Key::F2, egui::Key::Enter] {
        frames.send(
            &mut workspace,
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(workspace.inline_rename.is_none(), "{key:?}");
    }
    run(&mut workspace, C::Cut, &context);
    assert!(!workspace.has_clipboard_items());
}

/// No line of a row's, the background's or a heading's menu is left out of
/// the edition, and none is there disabled.
#[test]
fn the_context_menus_have_no_left_out_command() {
    fn titles(entries: &[MenuEntry], found: &mut Vec<String>) {
        for entry in entries {
            match entry {
                MenuEntry::Item { title, .. } => found.push(title.to_lowercase()),
                MenuEntry::Submenu { title, entries, .. } => {
                    found.push(title.to_lowercase());
                    titles(entries, found);
                }
                MenuEntry::Separator => {}
            }
        }
    }
    let fixture = Fixture::new(b"unused.txt");
    let mut lines = [Vec::new(), Vec::new(), Vec::new()];
    for (edition, found) in [
        BuildVariant::Full,
        BuildVariant::Free,
        BuildVariant::UnpackerFree,
    ]
    .into_iter()
    .zip(&mut lines)
    {
        let context = egui::Context::default();
        let mut workspace = opened_zip(&fixture, &context);
        workspace.edition = edition;
        workspace.open(fixture.path.clone(), &context);
        finish_job(&mut workspace);
        workspace.set_native_context_menus(true);
        native_workspace_frame(&context, &mut workspace, SIZE, 0, vec![]);
        for (frame, name) in [(1, "notes.txt"), (10, "Docs")] {
            let output = native_workspace_frame(&context, &mut workspace, SIZE, frame, vec![]);
            let (label, _) = painted_text_rect(&output, name).expect("the row");
            click_workspace(
                &context,
                &mut workspace,
                SIZE,
                label.center(),
                egui::PointerButton::Secondary,
                frame + 1,
            );
            let menu = workspace.take_context_menu().expect("a menu request");
            titles(&menu.entries, found);
            workspace.answer_context_menu(None, &context);
        }
    }
    let [full, free, unpacker] = lines;
    for (title, in_free, in_unpacker) in [
        ("rename…", false, false),
        ("cut", false, false),
        ("copy", true, false),
        ("delete selected", true, false),
        ("preview", true, true),
    ] {
        assert!(full.iter().any(|line| line == title), "{title}: {full:?}");
        assert_eq!(free.iter().any(|line| line == title), in_free, "{title}");
        assert_eq!(
            unpacker.iter().any(|line| line == title),
            in_unpacker,
            "{title}: {unpacker:?}"
        );
    }
    for text in ["preset", "editor", "update", "freshen", "synchronize"] {
        for (edition, lines) in [("free", &free), ("unpacker", &unpacker)] {
            assert!(
                !lines.iter().any(|line| line.contains(text)),
                "{edition} {text}: {lines:?}"
            );
        }
    }
    for text in ["paste", "new folder", "add", "delete"] {
        assert!(
            !unpacker.iter().any(|line| line.contains(text)),
            "{text}: {unpacker:?}"
        );
    }
}

/// The worker is asked directly, as no command of the window does.
#[test]
fn the_worker_refuses_a_left_out_edit() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_zip(&fixture, &context);
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(0),
            name: "other.txt".into(),
        },
        &context,
    );
    if workspace.current.is_some() {
        finish_job(&mut workspace);
    }
    assert!(!workspace.has_staged_edits());
    assert!(workspace.error.is_some());
    workspace.error = None;
    workspace.move_items(vec![RowKey::Entry(0)], "Archive".into(), &context);
    if workspace.current.is_some() {
        finish_job(&mut workspace);
    }
    assert!(!workspace.has_staged_edits());
}

#[test]
fn settings_has_no_page_for_what_is_left_out() {
    let context = egui::Context::default();
    let pages = |edition| -> Vec<String> {
        let mut workspace = ArchiveWorkspace {
            edition,
            ..ArchiveWorkspace::default()
        };
        workspace.set_form_host(crate::FormHost::Modeless);
        workspace.dispatch_command(C::OpenSettings, &context);
        workspace
            .form(crate::FormWindow::Settings, &context)
            .expect("the window is open")
            .pages
            .into_iter()
            .map(|page| page.title)
            .collect()
    };
    let full = pages(BuildVariant::Full);
    for (edition, left_out) in [
        (BuildVariant::Free, &["Filters", "Presets"][..]),
        (
            BuildVariant::UnpackerFree,
            &["Creating and Saving", "Filters", "Presets"],
        ),
    ] {
        let kept = pages(edition);
        let gone: Vec<_> = full
            .iter()
            .filter(|page| !kept.contains(page))
            .map(String::as_str)
            .collect();
        let expected: Vec<_> = left_out
            .iter()
            .map(|title| crate::new_archive::platform_case(title))
            .collect();
        assert_eq!(gone, expected, "{edition:?} {full:?}");
    }
}

/// The commands a search finds are the menus', so it has no left-out one.
#[test]
fn the_menus_lose_whole_submenus_and_no_separator_stays_alone() {
    fn check(entries: &[MenuEntry], path: &str) {
        let separator = |entry: &MenuEntry| matches!(entry, MenuEntry::Separator);
        assert!(!entries.first().is_some_and(separator), "{path}");
        assert!(!entries.last().is_some_and(separator), "{path}");
        assert!(
            !entries
                .windows(2)
                .any(|pair| separator(&pair[0]) && separator(&pair[1])),
            "{path}"
        );
        for entry in entries {
            if let MenuEntry::Submenu { title, entries, .. } = entry {
                assert!(
                    !title.contains("Update") && !title.contains("Preset"),
                    "{title}"
                );
                check(entries, title);
            }
        }
    }
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let workspace = opened_zip(&fixture, &context);
    check(&workspace.desktop_menus(), "the menu bar");
    assert_eq!(
        workspace.preset_menu(PresetKind::Extract),
        PresetMenu::default()
    );
}

/// A nested archive has no save-back, and one in a format the edition only
/// reads says so in the same place as at the top level.
#[test]
fn an_archive_inside_another_is_read_only_too() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let [rar, _] = archives_it_only_reads(&fixture);
    let inner = fs::read(rar).unwrap();
    fs::write(&fixture.path, stored_zip_entries(&[(b"inner.rar", &inner)])).unwrap();
    let mut workspace = opened(&fixture.path, &context);
    workspace.open_file(0, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(workspace.levels.depth(), 1);
    workspace.select_row(0, egui::Modifiers::NONE);
    let state = workspace.toolbar_state();
    assert!(state.can_extract_all && !state.can_delete && !state.can_add);
    assert!(!state.can_save && !state.can_save_as);
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn the_native_archive_drag_obeys_the_editions_transfer_capability() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_archive_drag_attached(true);
    for (edition, available) in [
        (BuildVariant::Full, true),
        (BuildVariant::Free, true),
        (BuildVariant::UnpackerFree, false),
    ] {
        workspace.edition = edition;
        assert_eq!(workspace.can_begin_archive_drag(), available, "{edition:?}");
    }
}
