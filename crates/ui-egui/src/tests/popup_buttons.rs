//! Pop-up buttons whose menus the workspace draws, as on Linux (#166): the
//! Settings filename fallback, the filename review's encoding and the
//! extraction policies. Each button names its purpose and value with the
//! pop-up role, its menu marks the current choice, and the chosen item
//! applies through the same command a native menu sends.

use arcforge_core::archive::ConflictChoice;
use egui::accesskit::Role;

use super::*;

/// Exercise the same click, dismiss and reopen sequence as on the
/// desktop. No Tab, focus request or subsequent pointer click intervenes.
pub(super) fn dismiss_and_reopen_choice(
    context: &egui::Context,
    workspace: &mut ArchiveWorkspace,
    size: egui::Vec2,
    center: egui::Pos2,
) {
    click_workspace(
        context,
        workspace,
        size,
        center,
        egui::PointerButton::Primary,
        3,
    );
    native_workspace_frame(context, workspace, size, 6, vec![]);
    let before = drawn_items(workspace);
    for (frame, key) in [
        (7, egui::Key::Escape),
        (10, egui::Key::Space),
        (13, egui::Key::Escape),
        (16, egui::Key::Enter),
    ] {
        let press = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        native_workspace_frame(context, workspace, size, frame, vec![press(true)]);
        native_workspace_frame(context, workspace, size, frame + 1, vec![press(false)]);
        native_workspace_frame(context, workspace, size, frame + 2, vec![]);
        if key == egui::Key::Escape {
            assert!(workspace.drawn_menu.is_none(), "Escape dismisses the menu");
        } else {
            assert!(
                workspace.drawn_menu.is_some(),
                "{key:?} should reopen the same pop-up button"
            );
            assert_eq!(drawn_items(workspace), before);
        }
    }
}

#[test]
fn escape_restores_checksum_button_for_space_and_enter() {
    let fixture = Fixture::new(b"Notes.txt");
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_inspector = true;
    workspace.inspector_tab = 1;
    workspace.select_row(0, egui::Modifiers::NONE);
    let size = egui::vec2(1280.0, 900.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let button = popup_button(&output, "Checksum algorithm", "CRC32");
    dismiss_and_reopen_choice(&context, &mut workspace, size, button.center());
    assert!(
        workspace.preview_window.is_none(),
        "Space belongs to the button"
    );
}

/// The bounds of the pop-up button that chooses `name` and shows `value`,
/// with the name and value screen readers hear on this platform.
fn popup_button(output: &egui::FullOutput, name: &str, value: &str) -> egui::Rect {
    let label = crate::row_menu::popup_name(egui::os::OperatingSystem::default(), name, value);
    let label = label.as_str();
    let update = output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("enabled accessibility tree");
    let names: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::ComboBox)
        .filter_map(|(_, node)| node.label())
        .collect();
    let bounds = update
        .nodes
        .iter()
        .find(|(_, node)| {
            node.role() == Role::ComboBox
                && node.label() == Some(label)
                && node.value() == Some(value)
        })
        .and_then(|(_, node)| node.bounds())
        .unwrap_or_else(|| panic!("no pop-up button {label:?} among {names:?}"));
    egui::Rect::from_min_max(
        egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
        egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
    )
}

/// The drawn menu's item titles and the one marked as current.
fn drawn_items(workspace: &ArchiveWorkspace) -> (Vec<String>, Option<String>) {
    let pending = workspace.drawn_menu.as_ref().expect("a drawn menu");
    let mut titles = Vec::new();
    let mut checked = None;
    for entry in &pending.menu.entries {
        if let MenuEntry::Item {
            title,
            checked: state,
            radio: true,
            ..
        } = entry
        {
            titles.push(title.clone());
            if *state == Some(true) {
                checked = Some(title.clone());
            }
        }
    }
    (titles, checked)
}

/// Move the drawn menu's highlight to `title` with the arrow keys and
/// press Return, as a keyboard user does.
fn choose_drawn(
    context: &egui::Context,
    workspace: &mut ArchiveWorkspace,
    size: egui::Vec2,
    mut frame: u32,
    title: &str,
) -> u32 {
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let target = workspace
        .drawn_menu
        .as_ref()
        .expect("a drawn menu")
        .menu
        .entries
        .iter()
        .position(|entry| matches!(entry, MenuEntry::Item { title: shown, .. } if shown == title))
        .unwrap_or_else(|| panic!("{title} is in the menu"));
    for _ in 0..64 {
        let focus = workspace.drawn_menu.as_ref().and_then(|menu| menu.focus);
        if focus == Some(target) {
            break;
        }
        native_workspace_frame(
            context,
            workspace,
            size,
            frame,
            vec![key(egui::Key::ArrowDown)],
        );
        frame += 1;
    }
    native_workspace_frame(context, workspace, size, frame, vec![key(egui::Key::Enter)]);
    frame + 1
}

/// A ZIP whose legacy name decodes differently in CP437 and CP850.
fn legacy_workspace(fixture: &Fixture, context: &egui::Context) -> ArchiveWorkspace {
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"S\x9bren.txt", b"first"), (b"other.txt", b"second")]),
    )
    .unwrap();
    configure_style(context);
    context.enable_accesskit();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), context);
    finish_job(&mut workspace);
    assert!(!workspace.native_context_menus);
    workspace
}

#[test]
fn the_settings_filename_fallback_is_a_pop_up_button_with_a_drawn_menu() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = legacy_workspace(&fixture, &context);
    let source = fs::read(&fixture.path).unwrap();
    let size = egui::vec2(1300.0, 900.0);
    workspace.open_settings(Some(crate::SettingsPage::Opening));
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let button = popup_button(&output, "Filename encoding", AUTOMATIC_ENCODING);

    click_workspace(
        &context,
        &mut workspace,
        size,
        button.center(),
        egui::PointerButton::Primary,
        3,
    );
    assert!(
        workspace.take_context_menu().is_none(),
        "no shell shows menus here"
    );
    let (titles, checked) = drawn_items(&workspace);
    assert_eq!(titles.len(), FilenameEncoding::ALL.len() + 1);
    assert_eq!(titles[0], AUTOMATIC_ENCODING);
    assert_eq!(checked.as_deref(), Some(AUTOMATIC_ENCODING));

    choose_drawn(
        &context,
        &mut workspace,
        size,
        6,
        FilenameEncoding::Cp850.label(),
    );
    assert!(workspace.drawn_menu.is_none());
    assert!(
        !workspace.filename_review.open,
        "the choice waits for Review"
    );
    let output = native_workspace_frame(&context, &mut workspace, size, 40, vec![]);
    popup_button(
        &output,
        "Filename encoding",
        FilenameEncoding::Cp850.label(),
    );
    let review = painted_text_rect(&output, "Review…").expect("the review button");
    click_workspace(
        &context,
        &mut workspace,
        size,
        review.0.center(),
        egui::PointerButton::Primary,
        41,
    );
    finish_job(&mut workspace);
    assert!(workspace.filename_review.open);
    assert_eq!(
        workspace.filename_review.choice.encoding,
        Some(FilenameEncoding::Cp850)
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
}

#[test]
fn the_review_encoding_menu_applies_its_choice_and_ignores_a_stale_one() {
    use super::super::filename_review::ReviewScope;
    use super::super::row_menu::EncodingMenu;

    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = legacy_workspace(&fixture, &context);
    let cp437 = FilenameChoice {
        encoding: Some(FilenameEncoding::Cp437),
        ..FilenameChoice::default()
    };
    workspace.preview_filename_choice(ReviewScope::Archive, cp437, &context);
    finish_job(&mut workspace);
    assert!(workspace.inline_filename_review());
    let size = egui::vec2(1300.0, 900.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let button = popup_button(
        &output,
        "Filename encoding",
        FilenameEncoding::Cp437.label(),
    );

    click_workspace(
        &context,
        &mut workspace,
        size,
        button.center(),
        egui::PointerButton::Primary,
        3,
    );
    let (_, checked) = drawn_items(&workspace);
    assert_eq!(checked.as_deref(), Some(FilenameEncoding::Cp437.label()));
    choose_drawn(
        &context,
        &mut workspace,
        size,
        6,
        FilenameEncoding::Cp850.label(),
    );
    finish_job(&mut workspace);
    assert!(workspace.drawn_menu.is_none());
    assert_eq!(
        workspace.filename_review.choice.encoding,
        Some(FilenameEncoding::Cp850)
    );

    // A menu answered after the choice changed elsewhere does nothing.
    workspace.run_menu_command(
        MenuCommand::ChooseEncoding {
            menu: EncodingMenu::ReviewFilename,
            previous: cp437,
            encoding: None,
        },
        &context,
    );
    assert_eq!(
        workspace.filename_review.choice.encoding,
        Some(FilenameEncoding::Cp850)
    );
}

#[test]
fn extraction_policies_open_a_drawn_menu_without_native_menus() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"Project/a.txt", b"new")]),
    )
    .unwrap();
    let out = fixture.directory.join("out");
    fs::create_dir(&out).unwrap();
    fs::write(out.join("a.txt"), b"old").unwrap();
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = ArchiveWorkspace {
        document: Some(fixture.document()),
        ..Default::default()
    };
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    workspace.extraction.expanded = true;
    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction.placement_chosen = true;
    let size = egui::vec2(1100.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let button = popup_button(&output, "If a file exists", "Ask");
    popup_button(&output, "If a folder exists", "Merge");

    click_workspace(
        &context,
        &mut workspace,
        size,
        button.center(),
        egui::PointerButton::Primary,
        3,
    );
    assert!(workspace.take_context_menu().is_none());
    let (titles, checked) = drawn_items(&workspace);
    assert_eq!(
        titles,
        ["Ask", "Replace", "Replace if newer", "Keep both", "Skip"]
    );
    assert_eq!(checked.as_deref(), Some("Ask"));
    choose_drawn(&context, &mut workspace, size, 6, "Keep both");
    assert!(workspace.drawn_menu.is_none());
    assert_eq!(
        workspace.extraction_defaults.files,
        ConflictChoice::KeepBoth
    );
    assert!(workspace.extraction.open);
    assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"old");
}

/// The name of a pop-up button is its purpose and the value its choice,
/// except over AT-SPI, which has no text value for a combo box and hears the
/// choice in the name.
#[test]
fn a_pop_up_button_reports_its_purpose_as_name_and_its_choice_as_value() {
    use egui::os::OperatingSystem;

    for (os, expected) in [
        (OperatingSystem::Mac, "Checksum algorithm"),
        (OperatingSystem::Windows, "Checksum algorithm"),
        (OperatingSystem::Nix, "Checksum algorithm, CRC32"),
    ] {
        let context = egui::Context::default();
        context.enable_accesskit();
        context.set_os(os);
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            crate::row_menu::native_choice_button(ui, "Checksum algorithm", "CRC32", 160.0);
        });
        output.textures_delta.clear();
        let update = output.platform_output.accesskit_update.unwrap();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::ComboBox)
            .expect("a pop-up button");
        assert_eq!(node.label(), Some(expected), "{os:?}");
        assert_eq!(node.value(), Some("CRC32"), "{os:?}");
        assert_eq!(node.is_expanded(), Some(false), "{os:?}");
    }
}

/// A path that does not fit loses its middle: its end names the folder, which
/// tells one destination from another (#793). Screen readers get all of it.
#[test]
fn a_long_value_loses_its_middle() {
    let context = egui::Context::default();
    context.enable_accesskit();
    configure_style(&context);
    let path = "/home/denis/Documents/Projects/Field work of this year/Archive shelf";
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        crate::row_menu::popup_button(ui, true, "Destination", path, Some(270.0));
    });
    output.textures_delta.clear();
    popup_button(&output, "Destination", path);
    let painted: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(&text.galley),
            _ => None,
        })
        .collect();
    let [shown] = painted[..] else {
        panic!("one text: {painted:?}")
    };
    let text = shown.text();
    assert!(text.starts_with("/home/"), "{text}");
    assert!(
        text.contains('…') && text.ends_with("/Archive shelf"),
        "{text}"
    );
    assert!(!shown.elided, "the button cut it once more: {text}");
}
