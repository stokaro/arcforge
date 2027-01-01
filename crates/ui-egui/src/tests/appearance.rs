//! The appearance follows the system unless the user picks one, and the
//! pick reaches the native window and survives a restart (#173).

use std::time::{Duration, Instant};

use super::*;

static NEXT_FOLDER: AtomicU64 = AtomicU64::new(0);

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-appearance-{}-{}",
            std::process::id(),
            NEXT_FOLDER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn settings(&self) -> PathBuf {
        self.0.join("ArcForge").join("settings.json")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One frame with the system appearance `system`, as winit or the Linux
/// portal reports it.
fn frame(
    context: &egui::Context,
    workspace: &mut ArchiveWorkspace,
    system: Option<egui::Theme>,
) -> egui::FullOutput {
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1100.0, 760.0),
            )),
            system_theme: system,
            ..Default::default()
        },
        |ui| workspace.show(ui),
    );
    output.textures_delta.clear();
    output
}

/// The appearance each frame asked the native window for.
fn window_themes(output: &egui::FullOutput) -> Vec<egui::SystemTheme> {
    output
        .viewport_output
        .values()
        .flat_map(|viewport| viewport.commands.iter())
        .filter_map(|command| match command {
            egui::ViewportCommand::SetTheme(theme) => Some(*theme),
            _ => None,
        })
        .collect()
}

fn wait_for_file(path: &Path, expected: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(text) = fs::read_to_string(path)
            && text.contains(expected)
        {
            return text;
        }
        assert!(
            Instant::now() < deadline,
            "{} never contained {expected}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// egui draws a focused editor's border in the color of selected text, which
/// is white on the white field (#740).
#[test]
fn a_focused_editor_has_a_border_in_the_accent_color() {
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        drop(frame(&context, &mut workspace, Some(theme)));
        let field = context.global_style().visuals.text_edit_bg_color();
        assert!(super::palette::contrast(crate::selection_color(), field) >= 3.0);

        let id = egui::Id::unique("focused-editor");
        let mut text = String::new();
        // The painted fields and the accent borders of a frame.
        let mut paint = |enabled| {
            let input = egui::RawInput {
                system_theme: Some(theme),
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                let edit = egui::TextEdit::singleline(&mut text).id(id);
                let response = ui.add_enabled(enabled, edit);
                crate::appearance::editor_outline(ui, &response);
            });
            output.textures_delta.clear();
            let rects = output.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) => Some(rect),
                _ => None,
            });
            let accent = egui::Stroke::new(2.0, crate::selection_color());
            let fields: Vec<_> = rects.clone().filter(|rect| rect.fill == field).collect();
            let borders: Vec<_> = rects.filter(|rect| rect.stroke == accent).collect();
            (
                fields.iter().map(|rect| rect.rect).collect::<Vec<_>>(),
                borders.iter().map(|rect| rect.rect).collect::<Vec<_>>(),
            )
        };
        assert_eq!(paint(true).1, [], "{theme:?} without the focus");
        context.memory_mut(|memory| memory.request_focus(id));
        let (fields, borders) = paint(true);
        assert_eq!(borders.len(), 1, "{theme:?}");
        assert!(fields.contains(&borders[0]), "{fields:?} {borders:?}");
        assert_eq!(paint(false).1, [], "{theme:?} turned off");
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[test]
fn settings_without_a_window_theme_follow_the_portal_and_explicit_choices() {
    use egui::Theme::{Dark, Light};

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let child = egui::ViewportId::from_hash_of("settings");
    for (preference, portal, expected) in [
        (Appearance::System, None, Light),
        (Appearance::System, Some(Dark), Dark),
        (Appearance::Light, Some(Dark), Light),
        (Appearance::System, Some(Dark), Dark),
        (Appearance::System, Some(Light), Light),
        (Appearance::Dark, Some(Light), Dark),
    ] {
        workspace.set_appearance(preference, &context);
        frame(&context, &mut workspace, portal);
        assert_eq!(context.theme(), expected);

        // eframe runs immediate windows without the application's input hook.
        let mut input = egui::RawInput {
            viewport_id: child,
            ..Default::default()
        };
        input.viewports.insert(
            child,
            egui::ViewportInfo {
                parent: Some(egui::ViewportId::ROOT),
                ..Default::default()
            },
        );
        let mut dark = None;
        let mut output = context.run_ui(input, |ui| dark = Some(ui.visuals().dark_mode));
        output.textures_delta.clear();
        assert_eq!(
            dark,
            Some(expected == Dark),
            "{preference:?} with {portal:?}"
        );
    }
}

#[test]
fn a_new_workspace_follows_the_system_appearance_as_it_changes() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let output = frame(&context, &mut workspace, Some(egui::Theme::Dark));
    assert_eq!(workspace.appearance(), Appearance::System);
    assert_eq!(window_themes(&output), [egui::SystemTheme::SystemDefault]);
    assert!(context.global_style().visuals.dark_mode);
    // The system switches to light while ArcForge runs.
    frame(&context, &mut workspace, Some(egui::Theme::Light));
    assert!(!context.global_style().visuals.dark_mode);
    // A system that reports nothing gets light.
    frame(&context, &mut workspace, None);
    assert!(!context.global_style().visuals.dark_mode);
}

fn dark_contrast() -> SystemContrast {
    use egui::Color32;
    SystemContrast {
        window: Color32::from_rgb(28, 29, 34),
        window_text: Color32::from_rgb(250, 245, 239),
        control: Color32::from_rgb(39, 43, 45),
        control_text: Color32::from_rgb(222, 230, 242),
        selection: Color32::from_rgb(146, 249, 219),
        selected_text: Color32::from_rgb(35, 29, 42),
        disabled_text: Color32::from_rgb(162, 162, 162),
        hyperlink: Color32::from_rgb(255, 215, 187),
        caption_text: Color32::from_rgb(15, 20, 25),
        inactive_caption_text: Color32::from_rgb(40, 35, 29),
    }
}

#[test]
fn windows_extraction_and_direct_mode_keep_contrast_text() {
    fn color(shape: &egui::Shape, label: &str) -> Option<egui::Color32> {
        match shape {
            egui::Shape::Text(text) if text.galley.job.text == label => {
                Some(text.galley.job.sections[0].format.color)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| color(s, label)),
            _ => None,
        }
    }

    let fixture = Fixture::new(b"contrast-guide.txt");
    let target = Folder::new();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        windows_workspace: true,
        ..Default::default()
    };
    workspace.set_system_contrast(Some(dark_contrast()));
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    super::post_actions::desktop(&mut workspace, &fixture.directory);
    workspace.direct_mode = true;
    workspace.present_extraction(ExtractionScope::All, target.0.clone(), false);
    workspace.extraction.expanded = true;
    let output = frame(&context, &mut workspace, Some(egui::Theme::Light));
    for label in [
        "Destination",
        "After extraction",
        "Output preview",
        "Direct Mode · Changes save immediately. Undo is unavailable.",
    ] {
        assert_eq!(
            output.shapes.iter().find_map(|s| color(&s.shape, label)),
            Some(dark_contrast().window_text),
            "{label}"
        );
    }
}

#[test]
fn contrast_theme_recolors_the_workspace_and_restores_the_chosen_appearance() {
    use egui::{Color32, Shape};

    fn painted(shape: &Shape, fill: Color32) -> bool {
        match shape {
            Shape::Rect(rect) => rect.fill == fill && rect.rect.width() > 80.0,
            Shape::Vec(shapes) => shapes.iter().any(|shape| painted(shape, fill)),
            _ => false,
        }
    }

    let fixture = Fixture::new(b"contrast-guide.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_appearance(Appearance::Light, &context);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    select_entry(&mut workspace, "contrast-guide.txt");
    let standard = frame(&context, &mut workspace, Some(egui::Theme::Light));
    let standard_visuals = context.global_style().visuals.clone();

    let contrast = dark_contrast();
    workspace.set_system_contrast(Some(contrast));
    let contrasted = frame(&context, &mut workspace, Some(egui::Theme::Light));
    assert_eq!(workspace.appearance(), Appearance::Light);
    for fill in [contrast.window, contrast.selection] {
        assert!(
            contrasted
                .shapes
                .iter()
                .any(|shape| painted(&shape.shape, fill))
        );
        assert!(
            !standard
                .shapes
                .iter()
                .any(|shape| painted(&shape.shape, fill))
        );
    }
    let visuals = context.global_style().visuals.clone();
    assert_eq!(visuals.text_color(), contrast.window_text);
    assert_eq!(visuals.selection.stroke.color, contrast.selected_text);
    assert_eq!(
        visuals.widgets.inactive.fg_stroke.color,
        contrast.control_text
    );

    use crate::appearance::ContrastScroll as _;
    let scrollbar = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 240.0),
            )),
            ..Default::default()
        },
        |ui| {
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical()
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .max_height(160.0)
                .show_contrasted(ui, |ui| {
                    assert_eq!(ui.visuals().widgets.inactive.bg_fill, contrast.control);
                    ui.add_space(400.0);
                });
            assert_eq!(ui.visuals().widgets.inactive.bg_fill, contrast.control);
        },
    );
    assert!(scrollbar.shapes.iter().any(|shape| matches!(
        &shape.shape,
        Shape::Rect(rect) if rect.fill == contrast.window_text
            && rect.rect.width() < 24.0 && rect.rect.height() > 25.0
    )));

    let mut query = String::new();
    let input_id = egui::Id::unique("contrast-test-search");
    context.memory_mut(|memory| memory.request_focus(input_id));
    let search = context.run_ui(egui::RawInput::default(), |ui| {
        let response = ui.add(
            egui::TextEdit::singleline(&mut query)
                .id(input_id)
                .text_color_opt(crate::appearance::editor_color(ui)),
        );
        assert!(response.has_focus());
        crate::appearance::editor_outline(ui, &response);
    });
    assert!(search.shapes.iter().any(|shape| matches!(
        &shape.shape,
        Shape::Rect(rect) if rect.stroke == egui::Stroke::new(2.0, contrast.window_text)
    )));

    workspace.set_system_contrast(None);
    let restored = frame(&context, &mut workspace, Some(egui::Theme::Light));
    assert!(
        !restored
            .shapes
            .iter()
            .any(|shape| painted(&shape.shape, contrast.selection))
    );
    let visuals = context.global_style().visuals.clone();
    assert_eq!(visuals.panel_fill, standard_visuals.panel_fill);
    assert_eq!(visuals.selection, standard_visuals.selection);
    assert_eq!(visuals.text_color(), standard_visuals.text_color());
    assert_eq!(workspace.appearance(), Appearance::Light);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_appearance_preserves_uncommitted_input_expansion_and_the_last_edit() {
    let fixture = Fixture::new(b"unused.txt");
    let original = stored_zip_entries(&[(b"Reports/Notes.txt", b"first")]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::Outline, &context);
    finish_job(&mut workspace);
    workspace.toggle_folder("Reports/".into(), &context);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.begin_inline_rename(&context);
    workspace.inline_rename.as_mut().unwrap().text = "Draft.txt".into();
    workspace.finish_inline_rename(&context, true);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.begin_inline_rename(&context);
    frame(&context, &mut workspace, Some(egui::Theme::Dark));
    workspace.inline_rename.as_mut().unwrap().text = "In progress".into();
    for (appearance, system, dark) in [
        (Appearance::Light, egui::Theme::Dark, false),
        (Appearance::Dark, egui::Theme::Light, true),
        (Appearance::System, egui::Theme::Dark, true),
        (Appearance::System, egui::Theme::Light, false),
    ] {
        workspace.dispatch_command(WorkspaceCommand::Appearance(appearance), &context);
        frame(&context, &mut workspace, Some(system));
        assert_eq!(context.global_style().visuals.dark_mode, dark);
        assert!(context.memory(|memory| memory.has_focus(rename::editor_id())));
        assert_eq!(
            workspace.inline_rename.as_ref().unwrap().text,
            "In progress"
        );
        assert!(workspace.toolbar_state().dirty);
        assert!(workspace.expanded_folders.contains("Reports/"));
        assert_eq!(workspace.selected_entries, BTreeSet::from([0]));
        assert_eq!(entry_name(&workspace, 0), "Reports/Draft.txt");
    }
    workspace.finish_inline_rename(&context, false);
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 0), "Reports/Notes.txt");
    assert!(!workspace.toolbar_state().dirty);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn a_chosen_appearance_reaches_the_window_and_survives_a_restart() {
    let folder = Folder::new();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(folder.settings(), &context);
    frame(&context, &mut workspace, Some(egui::Theme::Light));

    workspace.dispatch_command(WorkspaceCommand::Appearance(Appearance::Dark), &context);
    let output = frame(&context, &mut workspace, Some(egui::Theme::Light));
    assert!(
        context.global_style().visuals.dark_mode,
        "the light system no longer wins"
    );
    assert_eq!(window_themes(&output), [egui::SystemTheme::Dark]);
    assert_eq!(workspace.toolbar_state().appearance, Appearance::Dark);
    wait_for_file(&folder.settings(), "\"dark\"");

    // The next launch reads it before its first frame.
    let context = egui::Context::default();
    let mut restarted = ArchiveWorkspace::default();
    restarted.load_settings(folder.settings(), &context);
    assert_eq!(restarted.appearance(), Appearance::Dark);
    let output = frame(&context, &mut restarted, Some(egui::Theme::Light));
    assert!(context.global_style().visuals.dark_mode);
    assert_eq!(window_themes(&output), [egui::SystemTheme::Dark]);

    // Back to the system's choice.
    restarted.set_appearance(Appearance::System, &context);
    let output = frame(&context, &mut restarted, Some(egui::Theme::Light));
    assert!(!context.global_style().visuals.dark_mode);
    assert_eq!(window_themes(&output), [egui::SystemTheme::SystemDefault]);
    wait_for_file(&folder.settings(), "\"system\"");
}

#[test]
fn a_choice_made_just_before_quitting_is_saved() {
    let folder = Folder::new();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(folder.settings(), &context);
    workspace.set_appearance(Appearance::Dark, &context);
    drop(workspace);
    let saved = fs::read_to_string(folder.settings()).expect("the settings file");
    assert!(saved.contains("\"dark\""), "{saved}");
}

#[test]
fn an_unreadable_settings_file_is_reported_and_kept() {
    let folder = Folder::new();
    let path = folder.settings();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"{\"appearance\": ").unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(path.clone(), &context);
    assert_eq!(workspace.appearance(), Appearance::System);
    assert!(
        workspace.status.starts_with("Settings could not be read"),
        "{}",
        workspace.status
    );

    workspace.set_appearance(Appearance::Light, &context);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !workspace
        .status
        .starts_with("The appearance could not be saved")
    {
        assert!(Instant::now() < deadline, "{}", workspace.status);
        std::thread::sleep(Duration::from_millis(10));
        frame(&context, &mut workspace, None);
    }
    // The choice still applies for this session; the file is unchanged.
    assert!(!context.global_style().visuals.dark_mode);
    assert_eq!(fs::read(&path).unwrap(), b"{\"appearance\": ");
}

#[test]
fn the_view_menu_offers_each_appearance_in_the_platform_words() {
    let labels: Vec<&str> = Appearance::ALL
        .into_iter()
        .map(crate::appearance::label)
        .collect();
    let system = if cfg!(windows) {
        "Use system setting"
    } else if cfg!(target_os = "macos") {
        "System"
    } else {
        "Follow System Style"
    };
    assert_eq!(labels, [system, "Light", "Dark"]);
}

#[test]
fn showing_hidden_files_is_saved_and_read_at_the_next_launch() {
    let folder = Folder::new();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(folder.settings(), &context);
    assert!(!workspace.hidden_files_shown(), "hidden files start hidden");
    assert!(!workspace.toolbar_state().hidden_files_visible);

    workspace.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, &context);
    assert!(workspace.toolbar_state().hidden_files_visible);
    wait_for_file(&folder.settings(), "\"show_hidden_files\": true");
    // The appearance chosen in the same file stays.
    workspace.set_appearance(Appearance::Dark, &context);
    drop(workspace);

    let mut restarted = ArchiveWorkspace::default();
    restarted.load_settings(folder.settings(), &context);
    assert!(restarted.hidden_files_shown());
    assert_eq!(restarted.appearance(), Appearance::Dark);
    restarted.dispatch_command(WorkspaceCommand::ToggleHiddenFiles, &context);
    drop(restarted);
    let saved = fs::read_to_string(folder.settings()).unwrap();
    assert!(saved.contains("\"show_hidden_files\": false"), "{saved}");
}

/// UI Automation flagged the Hex view's unnamed horizontal scroll bar (#688).
#[test]
fn the_hex_view_names_its_scroll_bars() {
    use egui::accesskit::{Orientation, Role};

    let context = egui::Context::default();
    context.enable_accesskit();
    let text = "0".repeat(64 * 40);
    let frame = || {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(240.0, 200.0),
                )),
                ..Default::default()
            },
            |ui| crate::show_hex(ui, "hex-test", &text),
        );
        output.textures_delta.clear();
        output.platform_output.accesskit_update.unwrap()
    };
    frame();
    let update = frame();
    let bars: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::ScrollBar)
        .map(|(_, node)| (node.label().map(str::to_owned), node.orientation()))
        .collect();
    assert!(
        bars.contains(&(
            Some("Horizontal scroll bar".to_owned()),
            Some(Orientation::Horizontal)
        )),
        "{bars:?}"
    );
    assert!(bars.iter().all(|(label, _)| label.is_some()), "{bars:?}");
}

/// egui gives a focused button the colors of a pressed one (#787).
#[test]
fn a_focused_button_keeps_its_fill_and_has_a_border_in_the_accent_color() {
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        drop(frame(&context, &mut workspace, Some(theme)));
        let mut button = None;
        let mut paint = || {
            let input = egui::RawInput {
                system_theme: Some(theme),
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                button = Some(ui.button("Continue…").id);
            });
            output.textures_delta.clear();
            let frames: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) => Some((rect.fill, rect.stroke)),
                    _ => None,
                })
                .collect();
            (button.unwrap(), frames)
        };
        let fill = context.global_style().visuals.widgets.inactive.weak_bg_fill;
        let accent = egui::Stroke::new(2.0, crate::selection_color());
        let (id, frames) = paint();
        assert!(
            frames.iter().any(|(inside, _)| *inside == fill),
            "{frames:?}"
        );
        assert!(frames.iter().all(|(_, border)| *border != accent));
        context.memory_mut(|memory| memory.request_focus(id));
        paint();
        let (_, frames) = paint();
        assert!(frames.contains(&(fill, accent)), "{theme:?}: {frames:?}");
    }
}

#[test]
#[cfg(not(target_os = "macos"))]
fn windows_workspace_matches_the_archive_overview() {
    fn locate(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.job.text == label => Some(t.pos),
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| locate(s, label)),
            _ => None,
        }
    }
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        windows_workspace: true,
        show_inspector: true,
        show_sidebar: true,
        ..Default::default()
    };
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.recent_archives = vec![fixture.path.clone()];
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        drop(frame(&context, &mut workspace, Some(theme)));
        let output = frame(&context, &mut workspace, Some(theme));
        let pos = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| locate(&s.shape, label))
                .unwrap_or_else(|| panic!("missing {label}"))
        };
        let header = pos("Name");
        let preview = pos("Preview");
        assert!(
            (header.y - preview.y).abs() <= 5.,
            "headers {header:?} and {preview:?} must align"
        );
        assert!(pos("Recent archives").y > pos("Pinned folders").y);
        assert!(pos("Files").x > header.x);
        assert!(pos("Packed data").y > pos("Folders").y);
    }
}

#[test]
fn windows_inspector_only_reports_a_test_for_the_current_saved_archive() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        windows_workspace: true,
        show_inspector: true,
        ..Default::default()
    };
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let doc = workspace.document.clone().unwrap();
    assert!(workspace.verified_test_summary(&doc).is_none());
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.verified_test_summary(&doc),
        Some((workspace.status.clone(), 1))
    );
    let output = frame(&context, &mut workspace, Some(egui::Theme::Light));
    assert!(painted_text_rect(&output, "The entry is intact").is_some());
    workspace.source_changed = true;
    assert!(workspace.verified_test_summary(&doc).is_none());
    let output = frame(&context, &mut workspace, Some(egui::Theme::Light));
    assert!(painted_text_rect(&output, "The entry is intact").is_none());
    workspace.source_changed = false;
    workspace.generation += 1;
    assert!(workspace.verified_test_summary(&doc).is_none());
}

#[test]
fn windows_caption_glyphs_share_the_document_centre_and_leave_the_rest_of_the_band_clear() {
    use egui::{Color32, Rect, Shape, pos2, vec2};

    for dpi_scale in [1., 1.25, 1.5, 2.] {
        let context = egui::Context::default();
        context.set_theme(egui::Theme::Light);
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(dpi_scale);
        let area = Rect::from_min_size(pos2(300., 0.), vec2(144., 48.));
        let mut out = context.run_ui(input, |ui| {
            windows_workspace::caption_buttons(
                ui,
                area,
                windows_workspace::CaptionButtons {
                    hovered: Some(2),
                    pressed: false,
                    maximized: false,
                },
            );
        });
        out.textures_delta.clear();
        let mut glyphs = Vec::new();
        let mut hover = None;
        for paint in &out.shapes {
            match &paint.shape {
                Shape::LineSegment { points, .. } => glyphs.push(points[0].lerp(points[1], 0.5)),
                Shape::Rect(r) if r.stroke.width > 0. || r.rect.height() <= 1. => {
                    glyphs.push(r.rect.center())
                }
                Shape::Rect(r) if r.fill == Color32::from_rgb(196, 43, 28) => hover = Some(r.rect),
                _ => continue,
            }
            assert!(area.contains_rect(paint.clip_rect));
        }
        let close = hover.unwrap();
        assert_eq!(close.right(), area.right());
        assert_eq!(close.width(), 48.);
        assert_eq!(glyphs.len(), 4);
        for (c, x) in glyphs.iter().zip([326., 372., 420., 420.]) {
            assert!((c.x - x).abs() * dpi_scale <= 0.51);
            assert!((c.y - 25.).abs() * dpi_scale <= 0.51);
            if dpi_scale == 1.5 {
                assert_eq!((c.y * dpi_scale).floor(), 37.);
            }
        }
    }
}

#[test]
fn windows_idle_buttons_leave_the_document_material_visible_in_both_themes() {
    use egui::{Rect, Shape, pos2, vec2};

    let context = egui::Context::default();
    let area = Rect::from_min_size(pos2(300., 0.), vec2(144., 48.));
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        context.set_theme(theme);
        let mut out = context.run_ui(Default::default(), |ui| {
            windows_workspace::caption_buttons(
                ui,
                area,
                windows_workspace::CaptionButtons {
                    hovered: None,
                    pressed: false,
                    maximized: false,
                },
            );
        });
        out.textures_delta.clear();
        assert!(
            out.shapes
                .iter()
                .any(|s| matches!(s.shape, Shape::LineSegment { .. }))
        );
        for s in &out.shapes {
            if let Shape::Rect(r) = &s.shape {
                assert_ne!(r.rect, area, "idle button background in {theme:?}");
            }
        }
    }
}

#[test]
fn windows_title_material_is_anchored_to_the_window_and_clear_of_native_buttons() {
    use egui::{Color32, Rect, pos2, vec2};

    let context = egui::Context::default();
    let band = Rect::from_min_size(pos2(7., 8.), vec2(1024., 48.));
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        context.set_theme(theme);
        for width in [0., 144., 176., 256., 1060.] {
            let mut output = context.run_ui(Default::default(), |ui| {
                windows_workspace::caption_surface(ui, band, vec2(width, 30.));
            });
            output.textures_delta.clear();
            let buttons =
                Rect::from_min_size(pos2(band.right() - width, band.top()), vec2(width, 30.));
            if width > 0. {
                for shape in &output.shapes {
                    let paint = shape
                        .shape
                        .visual_bounding_rect()
                        .intersect(shape.clip_rect);
                    assert!(
                        !paint.intersect(buttons).is_positive(),
                        "{paint:?} over {buttons:?}"
                    );
                }
            }
            let layer = output.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Mesh(mesh) => Some((mesh, s.clip_rect)),
                _ => None,
            });
            if theme == egui::Theme::Dark || width > band.width() {
                assert!(layer.is_none());
                continue;
            }
            let (mesh, clip) = layer.unwrap();
            let area = mesh.calc_bounds().intersect(clip);
            assert!(area.right() <= band.right() - width);
            assert!(area.left() <= band.left());
            if width == 0. {
                // The material continues behind the full-height group.
                for (fraction, color) in [
                    (0.105, Color32::from_rgb(233, 237, 247)),
                    (0.85, Color32::from_rgb(237, 235, 247)),
                ] {
                    let x = band.left() + fraction * band.width();
                    let left = mesh.vertices.iter().rfind(|v| v.pos.x <= x).unwrap();
                    let right = mesh.vertices.iter().find(|v| v.pos.x >= x).unwrap();
                    assert_eq!((left.color, right.color), (color, color));
                }
            }
            if width > 0. {
                let edge = mesh
                    .vertices
                    .iter()
                    .rfind(|v| v.pos.x <= area.right())
                    .unwrap();
                assert_eq!(edge.color, Color32::from_rgb(239, 237, 247));
            }
            let center = band.center().x;
            let central = Color32::from_rgb(232, 235, 246);
            for x in [center - 64., center + 96.] {
                let left = mesh.vertices.iter().rfind(|v| v.pos.x <= x).unwrap();
                let right = mesh.vertices.iter().find(|v| v.pos.x >= x).unwrap();
                assert_eq!((left.color, right.color), (central, central));
            }
        }
    }
}

#[test]
#[cfg(not(target_os = "macos"))]
fn windows_light_archive_uses_the_design_selection_and_strip_rule() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        windows_workspace: true,
        show_desktop_toolbar: true,
        show_inspector: false,
        ..Default::default()
    };
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        drop(frame(&context, &mut workspace, Some(theme)));
        let output = frame(&context, &mut workspace, Some(theme));
        let (entry, _) = painted_row_rect(&output, "guide.txt").unwrap();
        let (footer, _) = painted_text_rect(&output, "guide.txt").unwrap();
        assert!(entry.bottom() < footer.top());
        let painted = |color, at: egui::Pos2| {
            output.shapes.iter().any(|s| {
                matches!(&s.shape, egui::Shape::Rect(r) if r.fill == color && r.rect.contains(at))
            })
        };
        let light = theme == egui::Theme::Light;
        let selection = if light {
            egui::Color32::from_rgb(229, 241, 251)
        } else {
            egui::Color32::from_rgb(28, 66, 92)
        };
        assert!(
            painted(selection, entry.center()),
            "{theme:?} row at {entry:?}"
        );
        let rule = egui::Color32::from_rgb(225, 227, 233);
        assert_eq!(
            output.shapes.iter().any(|s| {
                matches!(&s.shape, egui::Shape::Rect(r) if r.fill == rule
                    && r.rect.width() > 1000. && r.rect.height() == 1.
                    && r.rect.bottom() < entry.top())
            }),
            light,
            "{theme:?} command strip rule"
        );
    }
}

#[test]
#[cfg(not(target_os = "macos"))]
fn windows_light_archive_outlines_the_active_descendant_after_a_menu() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        windows_workspace: true,
        show_inspector: false,
        ..Default::default()
    };
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    drop(frame(&context, &mut workspace, Some(egui::Theme::Light)));

    let outlined = |output: &egui::FullOutput| {
        let (entry, _) = painted_row_rect(output, "guide.txt").unwrap();
        output.shapes.iter().any(|s| {
            matches!(&s.shape, egui::Shape::Rect(r)
                if r.stroke.width > 0. && r.rect.contains(entry.center())
                && r.rect.height() < 45. && r.rect.width() > 200.)
        })
    };
    // The title menu borrows focus. Escape returns it to the pane that
    // owned it, and does not give the list an editor's Undo history.
    workspace.set_native_context_menus(true);
    let pane = pane_focus::Pane::Archive.id();
    context.memory_mut(|m| m.request_focus(pane));
    workspace.open_desktop_menu(
        desktop_menu::DesktopMenuTarget::Heading(1),
        egui::Pos2::ZERO,
        &context,
    );
    let edit = workspace.take_context_menu().expect("native Edit menu");
    assert!(edit.entries.iter().any(|entry| matches!(entry,
        MenuEntry::Item { title, enabled: false, .. } if title == "Undo"
    )));
    context.memory_mut(|m| m.surrender_focus(pane));
    workspace.answer_context_menu(None, &context);
    let output = frame(&context, &mut workspace, Some(egui::Theme::Light));
    assert_eq!(workspace.archive_focus_holder(&context), Some(pane));
    assert!(
        outlined(&output),
        "native menu lost the archive focus border"
    );

    // A pointer click outside the list can leave the window itself
    // with an active descendant. It must not paint a second focus cue.
    context.memory_mut(|m| m.surrender_focus(pane));
    let output = frame(&context, &mut workspace, Some(egui::Theme::Light));
    assert_eq!(
        workspace.archive_focus_holder(&context),
        Some(egui::accesskit_root_id())
    );
    assert!(!outlined(&output), "window focus drew an extra row border");

    workspace.dispatch_command(WorkspaceCommand::FocusSearch, &context);
    drop(frame(&context, &mut workspace, Some(egui::Theme::Light)));
    let output = frame(&context, &mut workspace, Some(egui::Theme::Light));
    assert_eq!(workspace.archive_focus_holder(&context), None);
    assert!(!outlined(&output), "search must own the focus indicator");
}

#[test]
fn windows_short_dates_preserve_unknown_values() {
    use crate::windows_workspace::short_date;
    assert_eq!(short_date("2026-09-07 02:10:30"), "7 Sep 2026");
    assert_eq!(short_date("2024-02-29 12:00:00"), "29 Feb 2024");
    for raw in ["—", "2026-02-29", "not recorded", "Сентябрь"] {
        assert_eq!(short_date(raw), raw);
    }
}

#[test]
fn windows_reading_layout_scales_with_the_available_height_and_keeps_long_notes_bounded() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        windows_workspace: true,
        show_inspector: true,
        document: Some(fixture.document()),
        selected: Some(0),
        selected_entries: BTreeSet::from([0]),
        ..Default::default()
    };
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    for lines in [360, 600] {
        workspace.preview = Some(
            PreparedPreview::new(
                EntryPreviewPayload {
                    entry_id: 0,
                    bytes: Arc::new("one line of notes\n".repeat(lines).into_bytes()),
                    crc32_verified: true,
                },
                None,
                None,
                &CancellationToken::new(),
            )
            .unwrap(),
        );
        let output = frame(&context, &mut workspace, Some(egui::Theme::Light));
        let subtitle = painted_text_rect(
            &output,
            &format!("Text (UTF-8) · {}", format_bytes(18 * lines as u64)),
        );
        assert_eq!(subtitle.is_some(), lines == 360);
        if let Some((r, _)) = subtitle {
            let (title, _) = painted_text_rects(&output, "guide.txt")
                .into_iter()
                .find(|(t, _)| (t.left() - r.left()).abs() < 2.)
                .unwrap();
            assert!(r.top() - title.bottom() <= 9., "{title:?} {r:?}");
        }
    }
}

#[test]
fn windows_inspector_discards_the_verification_badge_when_the_source_changes() {
    let fixture = Fixture::new(b"guide.png");
    let context = egui::Context::default();
    let mut image = preview(0);
    image.image = Some(Arc::new(egui::ColorImage::new(
        [2, 1],
        vec![egui::Color32::LIGHT_BLUE; 2],
    )));
    let mut workspace = ArchiveWorkspace {
        windows_workspace: true,
        show_inspector: true,
        document: Some(fixture.document()),
        selected: Some(0),
        selected_entries: BTreeSet::from([0]),
        preview: Some(image),
        ..Default::default()
    };
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    let output = frame(&context, &mut workspace, Some(egui::Theme::Light));
    assert!(painted_text_rect(&output, "CRC32 verified").is_some());
    workspace.source_changed = true;
    let output = frame(&context, &mut workspace, Some(egui::Theme::Light));
    assert!(painted_text_rect(&output, "CRC32 verified").is_none());
}

#[cfg(not(target_os = "macos"))]
#[test]
fn windows_keeps_one_archive_path_across_the_footer_breakpoint() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        windows_workspace: true,
        show_sidebar: false,
        show_inspector: false,
        document: Some(fixture.document()),
        ..Default::default()
    };
    for (index, width) in (0..).zip([500., 560., 1024.]) {
        let output = native_workspace_frame(
            &context,
            &mut workspace,
            egui::vec2(width, 660.),
            index,
            vec![],
        );
        assert_eq!(
            painted_text_rects(&output, "fixture.zip").len(),
            1,
            "{width}"
        );
    }
}

#[test]
fn windows_inspector_keeps_the_comment_draft_and_its_actions_in_view() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        windows_workspace: true,
        show_inspector: true,
        document: Some(fixture.document()),
        ..Default::default()
    };
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    let initial = frame(&context, &mut workspace, Some(egui::Theme::Light));
    assert!(painted_text_rect(&initial, "Archive comment").is_some());
    workspace.comment_draft = Some(crate::comment::CommentDraft::new(
        workspace.generation,
        "A pending comment".into(),
    ));
    for _ in 0..15 {
        drop(frame(&context, &mut workspace, Some(egui::Theme::Light)));
    }
    let output = frame(&context, &mut workspace, Some(egui::Theme::Light));
    for label in ["A pending comment", "Cancel", "Save"] {
        let (bounds, clip) =
            painted_text_rect(&output, label).unwrap_or_else(|| panic!("missing {label}"));
        assert!(
            clip.expand(1.).contains_rect(bounds),
            "{label}: {bounds:?} in {clip:?}"
        );
    }
    assert_eq!(
        workspace.pending_comment_draft().as_deref(),
        Some("A pending comment")
    );
}

#[test]
fn windows_text_preview_has_a_left_heading_reading_area_and_current_verdict() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        windows_workspace: true,
        show_inspector: true,
        document: Some(fixture.document()),
        selected: Some(0),
        selected_entries: BTreeSet::from([0]),
        preview: Some(preview(0)),
        ..Default::default()
    };
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let output = frame(&context, &mut workspace, Some(theme));
        let pos = |label| {
            painted_text_rect(&output, label)
                .unwrap_or_else(|| panic!("missing {label}"))
                .0
        };
        let subtitle = pos("Text (UTF-8) · 2 B");
        let body = pos("hi");
        #[cfg(feature = "native-capture")]
        {
            let layout = workspace
                .capture_file_tab
                .expect("a measured text viewport");
            assert!(layout.preview_height >= layout.preview_floor && layout.preview_floor >= 100);
            assert!(
                layout.property_row_height > 0 && layout.disclosure_in_view,
                "{layout:?}"
            );
        }
        assert!(
            painted_text_rects(&output, "guide.txt")
                .iter()
                .any(|(r, _)| (r.left() - subtitle.left()).abs() < 2.
                    && r.bottom() <= subtitle.top() + 1.)
        );
        assert!(body.top() > subtitle.bottom() && body.left() > subtitle.left());
        let verified = pos("CRC32 verified");
        assert!(verified.top() - body.bottom() > 160.);
        assert!(painted_text_rect(&output, "All file properties").is_some());
        assert!(painted_text_rect(&output, "Attributes").is_none());
    }
    workspace.source_changed = true;
    let output = frame(&context, &mut workspace, Some(egui::Theme::Dark));
    assert!(painted_text_rect(&output, "CRC32 verified").is_none());
}

#[test]
fn windows_new_pin_moves_the_files_cursor_to_the_new_root_and_requests_scroll() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        windows_workspace: true,
        filesystem: Some(FilesystemBrowser::without_platform_places(context.clone()).unwrap()),
        ..Default::default()
    };
    workspace.load_settings(fixture.directory.join("settings.json"), &context);
    let base = std::env::current_dir().unwrap();
    workspace.add_favorite(base.join("first-pin"), &context);
    workspace.select_files_item(workspace.files_selected_index().unwrap());
    workspace.files_scroll_to_cursor = false;
    let last = base.join("second-pin");
    workspace.add_favorite(last.clone(), &context);
    let i = workspace.files_cursor_index().unwrap();
    assert_eq!(workspace.files_selected_index(), Some(i));
    assert_eq!(workspace.favorites_rows[i].path, last);
    assert_eq!(workspace.favorites_rows[i].depth, 0);
    assert!(workspace.files_scroll_to_cursor);
}
