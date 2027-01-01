//! How the inline name editor ends (#181): Return stages the name, Escape
//! cancels, and a click elsewhere stages it on macOS and Windows, as Finder
//! and Explorer do, and cancels it on Linux, as GNOME Files does.

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1300.0, 780.0);

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn preedit(text: &str) -> egui::Event {
    egui::Event::Ime(egui::ImeEvent::Preedit {
        text: text.into(),
        active_range_chars: None,
    })
}

/// notes.txt in the editor with `name` typed over its whole name, and the
/// label of the Docs folder row.
fn editing(
    fixture: &Fixture,
    context: &egui::Context,
    name: &str,
) -> (ArchiveWorkspace, egui::Rect) {
    let mut workspace = moving_workspace(fixture, context);
    let output = native_workspace_frame(context, &mut workspace, SIZE, 0, vec![]);
    let (docs, _) = painted_text_rect(&output, "Docs").expect("the Docs row");
    let notes = workspace
        .rows
        .iter()
        .position(|row| matches!(row.entry, Some(0)))
        .expect("the notes.txt row");
    workspace.select_row(notes, egui::Modifiers::NONE);
    workspace.begin_inline_rename(context);
    native_workspace_frame(context, &mut workspace, SIZE, 1, vec![]);
    workspace.inline_rename.as_mut().expect("the editor").text = name.into();
    native_workspace_frame(context, &mut workspace, SIZE, 2, vec![]);
    (workspace, docs)
}

fn selected_folder(workspace: &ArchiveWorkspace) -> Option<&str> {
    workspace.selected_folders.iter().next().map(String::as_str)
}

#[test]
fn a_click_on_another_row_stages_the_name_on_macos_and_windows_and_drops_it_on_linux() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, docs) = editing(&fixture, &context, "manual.txt");
    click_workspace(
        &context,
        &mut workspace,
        SIZE,
        docs.center(),
        egui::PointerButton::Primary,
        3,
    );
    finish_job(&mut workspace);
    native_workspace_frame(&context, &mut workspace, SIZE, 6, vec![]);
    assert!(workspace.inline_rename.is_none());
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let expected = if cfg!(any(target_os = "macos", windows)) {
        "manual.txt"
    } else {
        "notes.txt"
    };
    assert_eq!(entry_name(&workspace, 0), expected);
    assert_eq!(workspace.toolbar_state().dirty, expected == "manual.txt");
    // The click still selects the row it was on, once the name is staged.
    assert_eq!(selected_folder(&workspace), Some("Docs/"));
    assert_eq!(workspace.selection_count(), 1);
}

/// Where the list paints `name`. The path bar below it names the selected
/// item too, and which one a frame holds first depends on the platform.
fn name_in_the_list(output: &egui::FullOutput, name: &str) -> egui::Rect {
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == name => {
                Some(text.galley.rect.translate(text.pos.to_vec2()))
            }
            _ => None,
        })
        .min_by(|first, second| first.top().total_cmp(&second.top()))
        .expect("the name in the list")
}

/// The next row is painted over what reaches below the edited one (#740).
#[test]
fn the_editor_fits_its_row_and_keeps_the_name_in_place() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, _) = editing(&fixture, &context, "notes.txt");
    // The Inspector names the selected item too. It closes over a few frames.
    workspace.show_inspector = false;
    for frame in 3..9 {
        native_workspace_frame(&context, &mut workspace, SIZE, frame, vec![]);
    }
    let output = native_workspace_frame(&context, &mut workspace, SIZE, 9, vec![]);
    let edited = name_in_the_list(&output, "notes.txt");
    let field = context
        .read_response(crate::rename::editor_id())
        .unwrap()
        .rect;
    workspace.finish_inline_rename(&context, false);
    let output = native_workspace_frame(&context, &mut workspace, SIZE, 10, vec![]);
    let name = name_in_the_list(&output, "notes.txt");
    let docs = name_in_the_list(&output, "Docs");
    let row = METRICS.list_row;
    let rows = (name.center().y - docs.center().y).abs() / row;
    assert!(
        (rows - 1.0).abs() < 0.1,
        "{name:?} is not the row next to {docs:?}"
    );
    assert!(field.height() <= row, "{field:?} in a row of {row}");
    assert!(
        (field.center().y - name.center().y).abs() <= 1.0,
        "{field:?} {name:?}"
    );
    assert!(
        (edited.center().y - name.center().y).abs() <= 0.5,
        "{edited:?} {name:?}"
    );
}

#[test]
fn escape_drops_the_typed_name_everywhere() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, _) = editing(&fixture, &context, "manual.txt");
    native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        3,
        vec![key(egui::Key::Escape)],
    );
    finish_job(&mut workspace);
    assert!(workspace.inline_rename.is_none());
    assert_eq!(entry_name(&workspace, 0), "notes.txt");
    assert!(!workspace.toolbar_state().dirty);
}

#[test]
fn leaving_the_rename_field_does_not_stage_an_uncommitted_ime_candidate() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, docs) = editing(&fixture, &context, "notes.txt");
    native_workspace_frame(&context, &mut workspace, SIZE, 3, vec![preedit("資料")]);
    assert!(
        workspace
            .inline_rename
            .as_ref()
            .unwrap()
            .text
            .contains("資料")
    );
    click_workspace(
        &context,
        &mut workspace,
        SIZE,
        docs.center(),
        egui::PointerButton::Primary,
        4,
    );
    finish_job(&mut workspace);
    native_workspace_frame(&context, &mut workspace, SIZE, 7, vec![]);
    assert_eq!(entry_name(&workspace, 0), "notes.txt");
    assert!(!workspace.toolbar_state().dirty);
    assert_eq!(selected_folder(&workspace), Some("Docs/"));
    assert!(workspace.take_inline_rename_ime_discard());
    assert!(!workspace.take_inline_rename_ime_discard());

    workspace.selected_folders.clear();
    workspace.selected_entries.insert(0);
    workspace.begin_inline_rename(&context);
    native_workspace_frame(&context, &mut workspace, SIZE, 8, vec![preedit("")]);
    assert_eq!(workspace.inline_rename.as_ref().unwrap().text, "notes.txt");
    native_workspace_frame(&context, &mut workspace, SIZE, 9, vec![preedit("かな")]);
    native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        10,
        vec![key(egui::Key::Escape)],
    );
    assert!(workspace.inline_rename.is_none());
    assert!(workspace.take_inline_rename_ime_discard());
}

#[test]
fn confirming_an_ime_candidate_keeps_the_rename_editor_open_until_return() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, _) = editing(&fixture, &context, "notes.txt");
    native_workspace_frame(&context, &mut workspace, SIZE, 3, vec![preedit("しりょう")]);
    native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        4,
        vec![
            preedit(""),
            egui::Event::Ime(egui::ImeEvent::Commit("資料".into())),
            key(egui::Key::Enter),
        ],
    );
    let rename = workspace
        .inline_rename
        .as_ref()
        .expect("the editor stays open");
    assert_eq!(rename.text, "資料.txt");
    assert!(!workspace.toolbar_state().dirty);
    native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        5,
        vec![key(egui::Key::Enter)],
    );
    finish_job(&mut workspace);
    assert!(workspace.inline_rename.is_none());
    assert_eq!(entry_name(&workspace, 0), "資料.txt");
}

#[test]
fn canceling_either_kind_of_ime_candidate_restores_the_selected_name() {
    for clear in [
        preedit(""),
        egui::Event::Ime(egui::ImeEvent::Commit(String::new())),
    ] {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let (mut workspace, _) = editing(&fixture, &context, "notes.txt");
        native_workspace_frame(&context, &mut workspace, SIZE, 3, vec![preedit("資料")]);
        native_workspace_frame(&context, &mut workspace, SIZE, 4, vec![clear]);
        assert_eq!(workspace.inline_rename.as_ref().unwrap().text, "notes.txt");
        native_workspace_frame(
            &context,
            &mut workspace,
            SIZE,
            5,
            vec![key(egui::Key::Enter)],
        );
        finish_job(&mut workspace);
        assert_eq!(entry_name(&workspace, 0), "notes.txt");
        assert!(!workspace.toolbar_state().dirty);
    }
}

#[test]
fn canceling_the_next_candidate_keeps_the_preceding_commit_in_the_same_batch() {
    for clear_in_same_frame in [false, true] {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let (mut workspace, _) = editing(&fixture, &context, "notes.txt");
        native_workspace_frame(&context, &mut workspace, SIZE, 3, vec![preedit("しりょう")]);
        let mut batch = vec![
            preedit(""),
            egui::Event::Ime(egui::ImeEvent::Commit("資料".into())),
            preedit("いちらん"),
        ];
        if clear_in_same_frame {
            batch.push(preedit(""));
        }
        native_workspace_frame(&context, &mut workspace, SIZE, 4, batch);
        if !clear_in_same_frame {
            assert_eq!(
                workspace.inline_rename.as_ref().unwrap().text,
                "資料いちらん.txt"
            );
            native_workspace_frame(&context, &mut workspace, SIZE, 5, vec![preedit("")]);
        }
        assert_eq!(workspace.inline_rename.as_ref().unwrap().text, "資料.txt");
        native_workspace_frame(
            &context,
            &mut workspace,
            SIZE,
            6,
            vec![key(egui::Key::Enter)],
        );
        finish_job(&mut workspace);
        assert_eq!(entry_name(&workspace, 0), "資料.txt");
    }
}

#[test]
fn clicking_in_the_editor_and_pasting_discards_the_pending_candidate() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, _) = editing(&fixture, &context, "notes.txt");
    native_workspace_frame(&context, &mut workspace, SIZE, 3, vec![preedit("資料")]);
    let field = context
        .read_response(crate::rename::editor_id())
        .unwrap()
        .rect;
    click_workspace(
        &context,
        &mut workspace,
        SIZE,
        egui::pos2(field.right() - 3.0, field.center().y),
        egui::PointerButton::Primary,
        4,
    );
    assert_eq!(workspace.inline_rename.as_ref().unwrap().text, "notes.txt");
    native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        7,
        vec![egui::Event::Paste(".old".into())],
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        8,
        vec![key(egui::Key::Enter)],
    );
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 0), "notes.txt.old");
}

#[test]
fn deactivating_the_window_restores_the_draft_and_leaves_the_editor_open() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, _) = editing(&fixture, &context, "manual.txt");
    native_workspace_frame(&context, &mut workspace, SIZE, 3, vec![preedit("資料")]);
    let _ = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)),
            focused: false,
            events: vec![egui::Event::WindowFocused(false)],
            ..Default::default()
        },
        |ui| workspace.show(ui),
    );
    assert_eq!(workspace.inline_rename.as_ref().unwrap().text, "manual.txt");
    assert!(!workspace.toolbar_state().dirty);
    native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        5,
        vec![egui::Event::WindowFocused(true), key(egui::Key::Enter)],
    );
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 0), "manual.txt");
}

#[test]
fn a_refused_name_comes_back_in_the_editor_with_the_reason() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    // A folder already has the name.
    let (mut workspace, _) = editing(&fixture, &context, "Docs");
    native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        3,
        vec![key(egui::Key::Enter)],
    );
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 0), "notes.txt");
    assert!(
        workspace
            .error
            .as_deref()
            .is_some_and(|error| error.contains("\"Docs\"")),
        "{:?}",
        workspace.error
    );
    let rename = workspace
        .inline_rename
        .as_ref()
        .expect("the editor is back");
    assert_eq!(rename.key, RowKey::Entry(0));
    assert_eq!(rename.text, "Docs");
    // It takes the keyboard again.
    native_workspace_frame(&context, &mut workspace, SIZE, 4, vec![]);
    native_workspace_frame(&context, &mut workspace, SIZE, 5, vec![]);
    assert!(context.memory(|memory| memory.has_focus(crate::rename::editor_id())));
}

#[cfg(target_os = "macos")]
fn refused_name_on_mac(context: &egui::Context, fixture: &Fixture) -> ArchiveWorkspace {
    context.enable_accesskit();
    let (mut workspace, _) = editing(fixture, context, "Docs");
    native_workspace_frame(
        context,
        &mut workspace,
        SIZE,
        3,
        vec![key(egui::Key::Enter)],
    );
    finish_job(&mut workspace);
    for frame in 4..=5 {
        native_workspace_frame(context, &mut workspace, SIZE, frame, vec![]);
    }
    assert_eq!(workspace.inline_rename.as_ref().unwrap().text, "Docs");
    workspace
}

#[cfg(target_os = "macos")]
#[test]
fn mac_escape_dismisses_only_the_error_for_this_name() {
    let fixture = Fixture::new(b"unused.txt");
    for replaced in [false, true] {
        let context = egui::Context::default();
        let mut workspace = refused_name_on_mac(&context, &fixture);
        assert!(workspace.error.is_some());
        let other = replaced.then(|| "The archive changed on disk.".to_owned());
        if replaced {
            workspace.error.clone_from(&other);
        }
        native_workspace_frame(
            &context,
            &mut workspace,
            SIZE,
            6,
            vec![key(egui::Key::Escape)],
        );
        assert!(workspace.inline_rename.is_none());
        assert_eq!(workspace.error, other);
        assert_eq!(entry_name(&workspace, 0), "notes.txt");
        assert!(!workspace.toolbar_state().can_undo);
        assert!(!workspace.toolbar_state().dirty);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn mac_paste_interrupts_composition_and_clears_the_previous_conflict() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = refused_name_on_mac(&context, &fixture);
    native_workspace_frame(&context, &mut workspace, SIZE, 6, vec![preedit("資料")]);
    native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        7,
        vec![egui::Event::Paste("Corrected.txt".into())],
    );
    let editor = workspace.inline_rename.as_ref().unwrap();
    assert_eq!(editor.text, "Corrected.txt");
    assert_eq!(workspace.error, None);
    assert_eq!(editor.collision, None);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_canceling_composition_after_a_collision_restores_the_explanation() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = refused_name_on_mac(&context, &fixture);
    let reason = workspace.error.clone().unwrap();
    native_workspace_frame(&context, &mut workspace, SIZE, 6, vec![preedit("資料")]);
    native_workspace_frame(&context, &mut workspace, SIZE, 7, vec![preedit("")]);
    assert_eq!(workspace.inline_rename.as_ref().unwrap().text, "Docs");
    assert_eq!(workspace.error.as_ref(), Some(&reason));
    native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        8,
        vec![egui::Event::Ime(egui::ImeEvent::Commit("資料".into()))],
    );
    assert_eq!(workspace.inline_rename.as_ref().unwrap().text, "資料");
    assert_eq!(workspace.error, None);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_folder_name_collision_keeps_the_explanation_with_the_editor() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::NewFolder, &context);
    finish_job(&mut workspace);
    let folder = workspace.created_folder.take().unwrap();
    workspace.name_created_folder(&folder, &context);
    workspace.inline_rename.as_mut().unwrap().text = "notes.txt".into();
    workspace.finish_inline_rename(&context, true);
    finish_job(&mut workspace);
    let editor = workspace.inline_rename.as_ref().unwrap();
    assert_eq!(editor.text, "notes.txt");
    let explanation = editor.collision.as_ref().expect("folder collision help");
    assert!(explanation.contains("notes.txt"));
    assert_eq!(workspace.error.as_ref(), Some(explanation));
    workspace.finish_inline_rename(&context, false);
    assert!(workspace.error.is_none());
    assert!(workspace.has_staged_edits());
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits());
}

#[cfg(target_os = "macos")]
#[test]
fn mac_collision_explains_the_problem_on_the_editor_until_corrected() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = refused_name_on_mac(&context, &fixture);
    let help = |output: egui::FullOutput| {
        let update = output.platform_output.accesskit_update.unwrap();
        let (_, editor) = update
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("New name"))
            .unwrap();
        editor.description().map(str::to_owned)
    };
    let output = native_workspace_frame(&context, &mut workspace, SIZE, 6, vec![]);
    let detail = help(output).expect("explain the rejected name to VoiceOver");
    assert!(
        detail.contains("already in use") && detail.contains("Docs"),
        "{detail}"
    );
    let output = native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        7,
        vec![egui::Event::Text("Corrected.txt".into())],
    );
    assert_eq!(help(output), None);
    assert!(workspace.error.is_none());
    native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        8,
        vec![key(egui::Key::Enter)],
    );
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 0), "Corrected.txt");
    assert!(workspace.toolbar_state().can_undo);
}

/// A pointer click that chooses a drawn menu item is outside the newly
/// rendered editor. The first typed text must still replace the selected stem.
#[test]
fn clicking_rename_in_the_edit_menu_gives_the_new_editor_keyboard_focus() {
    use egui::{Event, Key, Modifiers, PointerButton};

    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Nix);
    configure_style(&context);
    context.global_style_mut(|style| style.spacing.default_area_size.y = 96.0);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row(0, Modifiers::NONE);
    let render = |workspace: &mut ArchiveWorkspace, events| {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)),
                events,
                ..Default::default()
            },
            |ui| {
                workspace.show_desktop_menu_bar(ui);
                workspace.entries(ui);
                desktop_menu::finish_menu_keyboard_focus(ui.ctx());
            },
        );
        output.textures_delta.clear();
        output
    };
    render(&mut workspace, vec![]);
    render(
        &mut workspace,
        vec![
            Event::ModifiersChanged(Modifiers::ALT),
            Event::Key {
                key: Key::E,
                physical_key: Some(Key::E),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::ALT,
            },
            Event::ModifiersChanged(Modifiers::NONE),
        ],
    );
    render(&mut workspace, vec![]);
    let menu = render(&mut workspace, vec![]);
    let (label, _) = painted_text_rect(&menu, "Rename…").expect("visible Edit action");
    let position = label.center();
    render(&mut workspace, vec![Event::PointerMoved(position)]);
    for pressed in [true, false] {
        render(
            &mut workspace,
            vec![Event::PointerButton {
                pos: position,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }

    assert!(!egui::Popup::is_any_open(&context));
    let rename = workspace
        .inline_rename
        .as_ref()
        .expect("the opened name editor");
    assert_eq!(rename.text, "guide.txt");
    assert!(
        context.memory(|memory| memory.has_focus(crate::rename::editor_id())),
        "the first editor frame must retain keyboard focus"
    );
    render(&mut workspace, vec![Event::Text("manual".into())]);
    assert_eq!(workspace.inline_rename.as_ref().unwrap().text, "manual.txt");
}

#[test]
fn opening_edit_with_the_pointer_keeps_rename_and_undoes_only_its_text() {
    use egui::{Event, Modifiers, PointerButton};

    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Nix);
    let (mut workspace, _) = editing(&fixture, &context, "notes.txt");
    let render = |workspace: &mut ArchiveWorkspace, events| {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)),
                events,
                ..Default::default()
            },
            |ui| {
                workspace.apply_pending_text_history(ui.ctx());
                workspace.show_desktop_menu_bar(ui);
                workspace.entries(ui);
                desktop_menu::finish_menu_keyboard_focus(ui.ctx());
            },
        );
        output.textures_delta.clear();
        output
    };
    let click = |workspace: &mut ArchiveWorkspace, position| {
        render(workspace, vec![Event::PointerMoved(position)]);
        for pressed in [true, false] {
            render(
                workspace,
                vec![Event::PointerButton {
                    pos: position,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    };
    render(
        &mut workspace,
        archive_key(egui::Key::A, Modifiers::COMMAND),
    );
    let workspace_frame = render(&mut workspace, vec![Event::Text("manual.txt".into())]);
    let (edit, _) = painted_text_rect(&workspace_frame, "Edit").expect("the Edit menu heading");
    click(&mut workspace, edit.center());
    for _ in 0..3 {
        render(&mut workspace, vec![]);
    }
    render(
        &mut workspace,
        archive_key(egui::Key::Escape, Modifiers::NONE),
    );
    render(&mut workspace, vec![]);
    assert_eq!(workspace.inline_rename.as_ref().unwrap().text, "manual.txt");
    assert!(context.text_edit_focused());

    for (action, expected) in [("Undo", "notes.txt"), ("Redo", "manual.txt")] {
        click(&mut workspace, edit.center());
        render(&mut workspace, vec![]);
        let menu = render(&mut workspace, vec![]);
        let (button, _) = painted_text_rect(&menu, action).expect("the text history command");
        click(&mut workspace, button.center());
        render(&mut workspace, vec![]);
        assert_eq!(workspace.inline_rename.as_ref().unwrap().text, expected);
        assert!(context.text_edit_focused());
        assert!(!workspace.has_staged_edits());
    }
}

#[test]
#[cfg(target_os = "macos")]
fn macos_missing_recent_stages_the_unfinished_name_before_asking() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, _) = editing(&fixture, &context, "manual.txt");
    let path = fixture.directory.join("absent.zip");
    workspace.recent_archives.push(path.clone());
    workspace.open_recent_archive(path, &context);
    finish_job(&mut workspace);
    native_workspace_frame(&context, &mut workspace, SIZE, 3, vec![]);
    finish_job(&mut workspace);
    assert!(workspace.native_alert_pending());
    workspace.answer_missing_recent(NativeAlertAnswer::Cancel, &context);
    assert_eq!(entry_name(&workspace, 0), "manual.txt");
    assert!(workspace.has_staged_edits());
}

#[test]
fn a_command_from_the_toolbar_or_menu_runs_after_the_typed_name_is_staged() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, _) = editing(&fixture, &context, "manual.txt");
    // Select All goes to the name field.
    workspace.dispatch_command(WorkspaceCommand::SelectAll, &context);
    assert!(workspace.inline_rename.is_some());
    workspace.dispatch_command(WorkspaceCommand::ViewFlat, &context);
    finish_job(&mut workspace);
    native_workspace_frame(&context, &mut workspace, SIZE, 3, vec![]);
    finish_job(&mut workspace);
    assert!(workspace.inline_rename.is_none());
    let expected = if cfg!(any(target_os = "macos", windows)) {
        "manual.txt"
    } else {
        "notes.txt"
    };
    assert_eq!(entry_name(&workspace, 0), expected);
    assert_eq!(workspace.view_mode, ViewMode::List, "the command ran");
}

#[test]
fn a_right_click_on_another_row_ends_the_edit_by_the_platform_rule() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, docs) = editing(&fixture, &context, "manual.txt");
    workspace.set_native_context_menus(true);
    click_workspace(
        &context,
        &mut workspace,
        SIZE,
        docs.center(),
        egui::PointerButton::Secondary,
        3,
    );
    finish_job(&mut workspace);
    assert!(workspace.inline_rename.is_none());
    if cfg!(any(target_os = "macos", windows)) {
        // The click staged the name; no menu for a selection that could not
        // follow it yet.
        assert_eq!(entry_name(&workspace, 0), "manual.txt");
        assert!(workspace.take_context_menu().is_none());
    } else {
        assert_eq!(entry_name(&workspace, 0), "notes.txt");
        assert!(workspace.take_context_menu().is_some());
    }
}

/// Cancelling the job that stages the name drops the click or command
/// that waited for it, so later clicks and jobs behave normally.
#[cfg(any(target_os = "macos", windows))]
#[test]
fn cancelling_the_rename_job_drops_what_waited_for_it() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, docs) = editing(&fixture, &context, "manual.txt");
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    assert!(workspace.rename_in_flight.is_some());
    assert!(workspace.command_after_rename.is_some());
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    assert!(workspace.rename_in_flight.is_none());
    assert!(workspace.command_after_rename.is_none());
    finish_job(&mut workspace);
    click_workspace(
        &context,
        &mut workspace,
        SIZE,
        docs.center(),
        egui::PointerButton::Primary,
        3,
    );
    assert_eq!(
        selected_folder(&workspace),
        Some("Docs/"),
        "the click selects"
    );
    workspace.dispatch_command(WorkspaceCommand::ViewFlat, &context);
    finish_job(&mut workspace);
    native_workspace_frame(&context, &mut workspace, SIZE, 6, vec![]);
    let document = workspace.document.as_ref().unwrap();
    assert!(document.edits.removed.is_empty(), "the Delete did not run");
    assert_eq!(entry_name(&workspace, 0), "notes.txt");
}

/// Save As from its shortcut stages the typed name first on macOS and
/// Windows, as the menu command does.
#[test]
fn the_save_as_shortcut_stages_the_typed_name_first() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, _) = editing(&fixture, &context, "manual.txt");
    let command_shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    native_workspace_frame_with(
        &context,
        &mut workspace,
        SIZE,
        3,
        vec![egui::Event::Key {
            key: egui::Key::S,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: command_shift,
        }],
        command_shift,
    );
    finish_job(&mut workspace);
    native_workspace_frame(&context, &mut workspace, SIZE, 4, vec![]);
    finish_job(&mut workspace);
    assert!(workspace.inline_rename.is_none());
    let expected = if cfg!(any(target_os = "macos", windows)) {
        "manual.txt"
    } else {
        "notes.txt"
    };
    assert_eq!(entry_name(&workspace, 0), expected);
    // Save As needs staged changes, which Linux's cancelled edit leaves none of.
    let picker = (expected == "manual.txt").then_some(NativePickerPurpose::SaveAs);
    assert_eq!(workspace.native_picker_request, picker);
}

/// A click on a folder inside the one being renamed selects it under the
/// new name.
#[cfg(any(target_os = "macos", windows))]
#[test]
fn a_click_inside_the_renamed_folder_selects_it_under_the_new_name() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.toggle_folder("Docs/".into(), &context);
    finish_job(&mut workspace);
    let output = native_workspace_frame(&context, &mut workspace, SIZE, 0, vec![]);
    let (images, _) = painted_text_rect(&output, "Images").expect("the Images row");
    workspace.select_row_key(
        &RowKey::Folder("Docs/".into()),
        egui::Modifiers::NONE,
        &context,
    );
    workspace.begin_inline_rename(&context);
    native_workspace_frame(&context, &mut workspace, SIZE, 1, vec![]);
    workspace.inline_rename.as_mut().expect("the editor").text = "Guides".into();
    native_workspace_frame(&context, &mut workspace, SIZE, 2, vec![]);
    click_workspace(
        &context,
        &mut workspace,
        SIZE,
        images.center(),
        egui::PointerButton::Primary,
        3,
    );
    finish_job(&mut workspace);
    native_workspace_frame(&context, &mut workspace, SIZE, 6, vec![]);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(selected_folder(&workspace), Some("Guides/Images/"));
}

#[test]
fn windows_first_pending_rename_keeps_the_last_row_above_the_change_bar() {
    let fixture = Fixture::new(b"unused.txt");
    let names: Vec<_> = (0..64).map(|i| format!("Note-{i:02}.txt")).collect();
    let entries: Vec<_> = names
        .iter()
        .map(|name| (name.as_bytes(), &b"x"[..]))
        .collect();
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    workspace.show_inspector = false;
    let size = egui::vec2(1180.0, 640.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let last = workspace.rows.len() - 1;
    workspace.select_row(last, egui::Modifiers::NONE);
    workspace.reveal_keyboard_row = Some(last);
    for frame in 1..5 {
        native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
    }
    let before = native_workspace_frame(&context, &mut workspace, size, 5, vec![]);
    let list = workspace.list_rect.unwrap();
    let original = name_in_the_list(&before, "Note-63.txt");
    assert!(list.contains_rect(original), "{list:?}, {original:?}");
    workspace.begin_inline_rename(&context);
    native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
    workspace.inline_rename.as_mut().unwrap().text = "Trip.txt".into();
    workspace.finish_inline_rename(&context, true);
    finish_job(&mut workspace);
    for frame in 7..11 {
        native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
    }
    let after = native_workspace_frame(&context, &mut workspace, size, 11, vec![]);
    let smaller = workspace.list_rect.unwrap();
    assert!(smaller.height() < list.height());
    assert_eq!(workspace.selected, Some(63));
    let renamed = name_in_the_list(&after, "Trip.txt");
    assert!(smaller.contains_rect(renamed), "{smaller:?}, {renamed:?}");
}
