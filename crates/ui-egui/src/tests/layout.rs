//! Which panes are shown and the list view survive a restart, whichever
//! command or button changed them.

use std::time::{Duration, Instant};

use super::*;

#[cfg(feature = "native-capture")]
#[test]
fn windows_zoomed_workspace_settles_with_files_folded_then_restores_it() {
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = ArchiveWorkspace {
        windows_workspace: true,
        show_sidebar: true,
        show_inspector: true,
        ..Default::default()
    };
    for (frame, width) in [900., 450., 900.].into_iter().enumerate() {
        native_workspace_frame(
            &context,
            &mut workspace,
            egui::vec2(width, 320.),
            frame as u32,
            vec![],
        );
        assert!(workspace.capture_panes_settled(), "at {width} points");
        let [files, archive, inspector] = workspace.capture_pane_widths();
        assert_eq!(files == 0., width == 450.);
        assert!(archive >= 279. && inspector > 0.);
        assert!(workspace.show_sidebar);
    }
}

#[cfg(feature = "native-capture")]
#[test]
fn windows_inspector_at_high_zoom_returns_to_the_filtered_selection() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    workspace.query = "guide".to_owned();
    workspace.filter(&context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    let selected = workspace.selected.expect("guide selected");
    let small = egui::vec2(450., 400.);
    let wide = egui::vec2(1100., 700.);
    let frame = |workspace: &mut ArchiveWorkspace, size, tick| {
        native_workspace_frame(&context, workspace, size, tick, vec![])
    };
    frame(&mut workspace, wide, 0);
    let split = workspace.capture_pane_widths();
    frame(&mut workspace, small, 1);
    workspace.focus_pane_from_row(pane_focus::Pane::Archive, &context);
    for (tick, tab) in [(2, 1), (3, 2), (4, 0)] {
        workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(tab), &context);
        let output = frame(&mut workspace, small, tick);
        assert!(painted_text_rect(&output, "Back").is_some());
        assert_eq!(workspace.capture_pane_widths(), [0., 0., small.x]);
        assert_eq!(workspace.selected, Some(selected));
        assert_eq!(workspace.inspector_tab, tab);
    }
    let output = frame(&mut workspace, small, 5);
    let (label, _) = painted_text_rect(&output, "Back").unwrap();
    click_workspace(
        &context,
        &mut workspace,
        small,
        label.center(),
        egui::PointerButton::Primary,
        6,
    );
    assert_eq!(workspace.selected, Some(selected));
    assert_eq!(workspace.applied_query, "guide");
    assert!(workspace.capture_pane_widths()[1] >= 280.);
    assert!(workspace.focus_archive_pane_anchor(&context));
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), &context);
    frame(&mut workspace, small, 9);
    native_workspace_frame(
        &context,
        &mut workspace,
        small,
        10,
        archive_key(egui::Key::Escape, egui::Modifiers::NONE),
    );
    assert!(workspace.capture_pane_widths()[1] >= 280.);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(2), &context);
    frame(&mut workspace, small, 11);
    frame(&mut workspace, wide, 12);
    assert_eq!(workspace.capture_pane_widths(), split);
    assert_eq!(workspace.selected, Some(selected));
    assert_eq!(workspace.inspector_tab, 2);
    frame(&mut workspace, small, 13);
    assert!(workspace.capture_pane_widths()[1] >= 280.);
}

static NEXT_FOLDER: AtomicU64 = AtomicU64::new(0);

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-layout-{}-{}",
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

fn frame(context: &egui::Context, workspace: &mut ArchiveWorkspace) {
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1100.0, 760.0),
            )),
            ..Default::default()
        },
        |ui| workspace.show(ui),
    );
    output.textures_delta.clear();
}

fn wait_for_settings(path: &Path, expected: impl Fn(&Settings) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if Settings::load(path).is_ok_and(|settings| expected(&settings)) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{} never matched",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn restarted(folder: &Folder) -> ArchiveWorkspace {
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(folder.settings(), &egui::Context::default());
    workspace
}

#[test]
fn hidden_panes_stay_hidden_after_a_restart() {
    let folder = Folder::new();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(folder.settings(), &context);
    assert!(workspace.show_sidebar && workspace.show_inspector);
    frame(&context, &mut workspace);
    // Nothing changed, so nothing is written.
    assert!(!folder.settings().exists());

    workspace.dispatch_command(WorkspaceCommand::ToggleFavorites, &context);
    workspace.dispatch_command(WorkspaceCommand::ToggleInspector, &context);
    frame(&context, &mut workspace);
    wait_for_settings(&folder.settings(), |settings| {
        !settings.favorites_visible() && !settings.inspector_visible()
    });
    let again = restarted(&folder);
    assert!(!again.show_sidebar && !again.show_inspector);

    // Get Info and Preview show the Inspector without its toggle; that is
    // kept as well.
    workspace.show_inspector = true;
    frame(&context, &mut workspace);
    wait_for_settings(&folder.settings(), Settings::inspector_visible);
    let again = restarted(&folder);
    assert!(!again.show_sidebar && again.show_inspector);
}

struct PaneReplay {
    context: egui::Context,
    scale: f32,
}

impl PaneReplay {
    fn new(scale: f32) -> Self {
        let context = egui::Context::default();
        configure_style(&context);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        Self { context, scale }
    }

    fn frame(
        &self,
        workspace: &mut ArchiveWorkspace,
        width: f32,
        events: Vec<egui::Event>,
    ) -> [f32; 2] {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 800.0),
            )),
            events,
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(self.scale);
        let mut output = self.context.run_ui(input, |ui| workspace.show(ui));
        output.textures_delta.clear();
        workspace.native_side_pane_widths()
    }

    fn drag(&self, workspace: &mut ArchiveWorkspace, start: f32, steps: &[(f32, [f32; 2])]) {
        let render =
            |workspace: &mut ArchiveWorkspace, events| self.frame(workspace, 1174.0, events);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut point = egui::pos2(start, 355.0);
        render(workspace, vec![egui::Event::PointerMoved(point)]);
        render(workspace, vec![button(point, true)]);
        for &(x, expected) in steps {
            point.x = x;
            assert_eq!(
                render(workspace, vec![egui::Event::PointerMoved(point)]),
                expected
            );
            assert_eq!(
                render(workspace, vec![]),
                expected,
                "a held divider drifted"
            );
        }
        let expected = steps.last().unwrap().1;
        assert_eq!(render(workspace, vec![button(point, false)]), expected);
        assert_eq!(render(workspace, vec![]), expected);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_default_panes_follow_the_window_until_a_divider_moves() {
    for scale in [1.0, 2.0] {
        let replay = PaneReplay::new(scale);
        let folder = Folder::new();
        let mut workspace = ArchiveWorkspace::default();
        workspace.load_settings(folder.settings(), &replay.context);
        workspace.set_native_toolbar_attached(true);
        let mut layout = [0.0, 0.0];
        for width in [1280.0, 1092.0, 900.0, 1174.0] {
            layout = replay.frame(&mut workspace, width, vec![]);
            let [files, inspector] = layout;
            assert!((files - width * 0.18).abs() <= 1.0, "{width} {layout:?}");
            assert!(
                (inspector - width * 0.33).abs() <= 1.0,
                "{width} {layout:?}"
            );
            assert!(width - files - inspector >= width * 0.49 - 1.0);
        }
        workspace.dispatch_command(WorkspaceCommand::ToggleInspector, &replay.context);
        let [files, hidden] = replay.frame(&mut workspace, 1092.0, vec![]);
        assert_eq!(hidden, 0.0);
        assert!((files - 1092.0 * 0.18).abs() <= 1.0);
        workspace.dispatch_command(WorkspaceCommand::ToggleInspector, &replay.context);
        assert_eq!(replay.frame(&mut workspace, 1174.0, vec![]), layout);
        replay.drag(&mut workspace, layout[0], &[(268.0, [268.0, layout[1]])]);
        let manual = [268.0, layout[1]];
        assert_eq!(replay.frame(&mut workspace, 1092.0, vec![]), manual);
        workspace.save_layout(&replay.context);
        drop(workspace);
        let saved = Settings::load(&folder.settings())
            .unwrap()
            .pane_sizes()
            .unwrap();
        // Settings store whole points even on a Retina display.
        let persisted = manual.map(f32::round);
        assert_eq!([saved.favorites, saved.inspector], persisted);
        assert_eq!(
            PaneReplay::new(scale).frame(&mut restarted(&folder), 1280.0, vec![]),
            persisted
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_default_panes_do_not_turn_into_manual_sizes_on_quit() {
    let replay = PaneReplay::new(1.0);
    let folder = Folder::new();
    let mut workspace = ArchiveWorkspace::new(None);
    workspace.load_settings(folder.settings(), &replay.context);
    replay.frame(&mut workspace, 1280.0, vec![]);
    workspace.dispatch_command(WorkspaceCommand::ToggleInspector, &replay.context);
    replay.frame(&mut workspace, 1092.0, vec![]);
    workspace.save_layout(&replay.context);
    drop(workspace);
    let saved = Settings::load(&folder.settings()).unwrap();
    assert!(!saved.inspector_visible());
    assert!(saved.pane_sizes().is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_default_width_of_the_hidden_inspector_is_current_when_files_moves() {
    let replay = PaneReplay::new(1.0);
    let mut workspace = ArchiveWorkspace::new(None);
    replay.frame(&mut workspace, 1280.0, vec![]);
    workspace.dispatch_command(WorkspaceCommand::ToggleInspector, &replay.context);
    let [left, hidden] = replay.frame(&mut workspace, 1174.0, vec![]);
    assert_eq!(hidden, 0.0);
    replay.drag(&mut workspace, left, &[(268.0, [268.0, 0.0])]);
    workspace.dispatch_command(WorkspaceCommand::ToggleInspector, &replay.context);
    let [left, right] = replay.frame(&mut workspace, 1174.0, vec![]);
    assert_eq!(left, 268.0);
    assert!((right - 1174.0 * 0.33).abs() <= 1.0, "{right}");
}

#[cfg(target_os = "macos")]
#[test]
fn macos_reset_releases_the_manual_divider_without_restarting() {
    let replay = PaneReplay::new(1.0);
    let folder = Folder::new();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(folder.settings(), &replay.context);
    let default = replay.frame(&mut workspace, 1174.0, vec![]);
    replay.drag(&mut workspace, default[0], &[(268.0, [268.0, default[1]])]);
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    workspace.reset_settings_dialog = Some(preferences::ResetSettingsDialog::default());
    workspace.service_reset_settings(&NoNativeParent, &replay.context);
    settle_settings_reset(&mut workspace, &replay.context);
    assert_eq!(replay.frame(&mut workspace, 1174.0, vec![]), default);
    let [files, inspector] = replay.frame(&mut workspace, 1092.0, vec![]);
    assert!((files - 1092.0 * 0.18).abs() <= 1.0);
    assert!((inspector - 1092.0 * 0.33).abs() <= 1.0);
    workspace.save_layout(&replay.context);
    drop(workspace);
    assert!(
        Settings::load(&folder.settings())
            .unwrap()
            .pane_sizes()
            .is_none()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_default_outline_fits_past_the_metadata_sample() {
    let fixture = Fixture::new(b"unused.txt");
    let names: Vec<_> = (0..=columns::AUTO_SIZE_SAMPLE_ROWS)
        .map(|number| format!("Lake {number:02}.png"))
        .collect();
    let entries: Vec<_> = names
        .iter()
        .map(|name| (name.as_bytes(), b"payload".as_slice()))
        .collect();
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    check_default_columns(&fixture, "Lake 00.png", 1050.0);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_default_outline_fits_the_measured_metadata_in_the_reference_window() {
    let fixture = Fixture::new(b"Alpine lake.png");
    check_default_columns(&fixture, "Alpine lake.png", 1092.0);
}

#[cfg(target_os = "macos")]
fn check_default_columns(fixture: &Fixture, first: &str, width: f32) {
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.sort_archive_rows(Column::Ratio, &context);
    finish_job(&mut workspace);
    let size = egui::vec2(width, 666.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    for name in [first, "Modified", "Size", "Kind", "Ratio", "100%"] {
        let (text, clip) =
            painted_text_rect(&output, name).unwrap_or_else(|| panic!("missing {name}"));
        assert!(
            text.left() >= clip.left() && text.right() <= clip.right(),
            "{name} {text:?} {clip:?}"
        );
    }
}

#[test]
fn files_can_use_the_spare_space_beside_the_inspector() {
    // At this width the old fixed split stopped Files at 335 points.
    for scale in [1.0, 2.0] {
        let replay = PaneReplay::new(scale);
        let mut workspace = ArchiveWorkspace::new(None);
        workspace.sidebar_width = 250.0;
        workspace.inspector_width = 280.0;
        if cfg!(target_os = "macos") {
            workspace.set_native_toolbar_attached(true);
            workspace.set_native_titlebar_inset(70.0);
        }
        let frame = |workspace: &mut ArchiveWorkspace| replay.frame(workspace, 1174.0, vec![]);
        assert_eq!(frame(&mut workspace), [250.0, 280.0]);
        let wide = [480.0, 280.0];
        replay.drag(
            &mut workspace,
            250.0,
            &[(780.0, [587.0, 280.0]), (480.0, wide)],
        );
        let [a, b] = replay.frame(&mut workspace, 840.0, vec![]);
        assert!(840.0 - a - b >= 280.0);
        assert_eq!(frame(&mut workspace), wide);
        workspace.dispatch_command(WorkspaceCommand::ToggleFavorites, &replay.context);
        assert_eq!(frame(&mut workspace), [0.0, 280.0]);
        workspace.dispatch_command(WorkspaceCommand::ToggleFavorites, &replay.context);
        assert_eq!(frame(&mut workspace), wide);
        replay.drag(&mut workspace, 894.0, &[(440.0, [480.0, 414.0])]);
        replay.drag(&mut workspace, 480.0, &[(750.0, [480.0, 414.0])]);
    }
}

#[test]
fn resizing_the_inspector_does_not_expand_a_temporarily_narrowed_files_pane() {
    for scale in [1.0, 2.0] {
        let replay = PaneReplay::new(scale);
        let mut workspace = ArchiveWorkspace::new(None);
        workspace.sidebar_width = 550.0;
        workspace.inspector_width = 420.0;
        assert_eq!(replay.frame(&mut workspace, 1400.0, vec![]), [550.0, 420.0]);
        let narrow = [474.0, 420.0];
        assert_eq!(replay.frame(&mut workspace, 1174.0, vec![]), narrow);
        let move_right = (824.0, [474.0, 350.0]);
        replay.drag(
            &mut workspace,
            754.0,
            &[move_right, (754.0, narrow), move_right],
        );
        assert_eq!(replay.frame(&mut workspace, 1400.0, vec![]), [550.0, 350.0]);

        // A deliberate Files drag can take the vacated space.
        assert_eq!(replay.frame(&mut workspace, 1174.0, vec![]), [544.0, 350.0]);
        replay.drag(&mut workspace, 824.0, &[(874.0, [544.0, 300.0])]);
        replay.drag(&mut workspace, 544.0, &[(565.0, [565.0, 300.0])]);
        assert_eq!(replay.frame(&mut workspace, 1400.0, vec![]), [565.0, 300.0]);
    }
}

#[test]
fn a_wide_files_pane_survives_a_restart_with_the_inspector_hidden_from_launch() {
    let folder = Folder::new();
    arcforge_core::settings::update(&folder.settings(), |settings| {
        settings.set_inspector_visible(false);
    })
    .unwrap();
    let replay = PaneReplay::new(2.0);
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(folder.settings(), &replay.context);
    let [left, right] = replay.frame(&mut workspace, 1174.0, vec![]);
    assert_eq!(right, 0.0);
    replay.drag(&mut workspace, left, &[(480.0, [480.0, 0.0])]);
    workspace.save_layout(&replay.context);
    wait_for_settings(&folder.settings(), |saved| {
        saved.pane_sizes().is_some_and(|s| s.favorites == 480.0)
    });
    let again = PaneReplay::new(2.0);
    assert_eq!(
        again.frame(&mut restarted(&folder), 1174.0, vec![]),
        [480.0, 0.0]
    );
}

#[test]
fn side_pane_dividers_collapse_and_reopen_from_their_platform_thresholds() {
    for (workspace_width, pane, usable, overshoot, command) in [
        (
            1280.0,
            0,
            Some(185.0),
            if cfg!(target_os = "macos") {
                70.0
            } else {
                120.0
            },
            WorkspaceCommand::ToggleFavorites,
        ),
        (
            1280.0,
            1,
            Some(960.0),
            if cfg!(target_os = "macos") {
                1150.0
            } else {
                1060.0
            },
            WorkspaceCommand::ToggleInspector,
        ),
        (450.0, 0, None, 25.0, WorkspaceCommand::ToggleFavorites),
        (450.0, 1, None, 420.0, WorkspaceCommand::ToggleInspector),
    ] {
        let context = egui::Context::default();
        let settings = Folder::new();
        arcforge_core::settings::update(&settings.settings(), |settings| {
            settings.set_pane_sizes(PaneSizes {
                favorites: 230.0,
                inspector: 380.0,
            });
        })
        .unwrap();
        configure_style(&context);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let mut workspace = ArchiveWorkspace::new(None);
        workspace.load_settings(settings.settings(), &context);
        if cfg!(target_os = "macos") {
            workspace.set_native_toolbar_attached(true);
            workspace.set_native_titlebar_inset(70.0);
        }
        let render_focused = |workspace: &mut ArchiveWorkspace, events, focused| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(workspace_width, 800.0),
                    )),
                    events,
                    focused,
                    ..Default::default()
                },
                |ui| workspace.show(ui),
            );
            output.textures_delta.clear();
        };
        let render = |workspace: &mut ArchiveWorkspace, events| {
            render_focused(workspace, events, true);
        };
        let sizes =
            |workspace: &ArchiveWorkspace| [workspace.sidebar_width, workspace.inspector_width];
        let visible =
            |workspace: &ArchiveWorkspace| [workspace.show_sidebar, workspace.show_inspector];
        render(&mut workspace, vec![]);
        let before = sizes(&workspace);
        let visible_widths = workspace.native_side_pane_widths();
        let x = if pane == 0 {
            visible_widths[0]
        } else {
            workspace_width - visible_widths[1]
        };
        let divider = egui::pos2(x, 355.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        render(&mut workspace, vec![egui::Event::PointerMoved(divider)]);
        render(&mut workspace, vec![button(divider, true)]);
        if let Some(usable) = usable {
            let narrow = egui::pos2(usable, divider.y);
            render(&mut workspace, vec![egui::Event::PointerMoved(narrow)]);
            assert!(visible(&workspace)[pane]);
            assert!(sizes(&workspace)[pane] < before[pane]);
        }

        let macos = cfg!(target_os = "macos");
        let minimum = if pane == 0 { 160.0 } else { 280.0 };
        let from_edge = |distance: f32| {
            let x = if pane == 0 {
                distance
            } else {
                workspace_width - distance
            };
            egui::pos2(x, divider.y)
        };
        if macos && usable.is_some() {
            for distance in [
                minimum * 0.75,
                minimum * 0.55,
                minimum + 20.0,
                minimum * 0.55,
            ] {
                render(
                    &mut workspace,
                    vec![egui::Event::PointerMoved(from_edge(distance))],
                );
                assert!(
                    visible(&workspace)[pane],
                    "Pane {pane} closed at distance {distance}"
                );
                assert!((sizes(&workspace)[pane] - distance.max(minimum)).abs() <= 1.0);
            }
            // The threshold belongs to the drag. It remains immediate even
            // while command-triggered transitions are animated.
            context.all_styles_mut(|style| style.animation_time = 0.25);
        }

        let past_minimum = egui::pos2(overshoot, divider.y);
        render(
            &mut workspace,
            vec![egui::Event::PointerMoved(past_minimum)],
        );
        assert!(!visible(&workspace)[pane]);
        assert!(visible(&workspace)[1 - pane]);
        let width_at_collapse = sizes(&workspace)[pane];
        assert!(
            (width_at_collapse - before[pane]).abs() <= 1.0,
            "Pane {pane} should remember the width before dragging: {width_at_collapse} vs {}",
            before[pane],
        );
        render(&mut workspace, vec![]);
        assert_eq!(workspace.native_side_pane_widths()[pane], 0.0);
        assert!(
            (workspace.native_side_pane_widths()[1 - pane] - visible_widths[1 - pane]).abs() <= 1.0
        );
        if usable.is_some() {
            let just_past_threshold = if macos { minimum * 0.55 } else { minimum + 5.0 };
            for distance in [just_past_threshold, minimum + 35.0] {
                render(
                    &mut workspace,
                    vec![egui::Event::PointerMoved(from_edge(distance))],
                );
                assert!(
                    visible(&workspace)[pane],
                    "Pane {pane} did not reopen while held"
                );
                assert!(
                    (workspace.native_side_pane_widths()[pane] - distance.max(minimum)).abs()
                        <= 1.0,
                    "Pane {pane} should track the held pointer in this frame",
                );
                if macos {
                    assert_eq!(
                        [
                            workspace.native_favorites_fraction,
                            workspace.native_inspector_fraction
                        ][pane],
                        1.0,
                        "The native split item must reopen in the same frame",
                    );
                }
            }
            render(
                &mut workspace,
                vec![egui::Event::PointerMoved(past_minimum)],
            );
            assert!(!visible(&workspace)[pane]);
            render(&mut workspace, vec![]);
            assert_eq!(workspace.native_side_pane_widths()[pane], 0.0);
        }
        if pane == 0 && usable.is_some() {
            // The pointer release can be delivered to a different window.
            render_focused(&mut workspace, vec![], false);
            render(
                &mut workspace,
                vec![egui::Event::PointerMoved(from_edge(minimum + 35.0))],
            );
            assert!(
                !visible(&workspace)[pane],
                "Focus loss must cancel the held divider"
            );
        }
        render(&mut workspace, vec![button(past_minimum, false)]);
        workspace.save_layout(&context);
        wait_for_settings(&settings.settings(), |saved| {
            let Some(widths) = saved.pane_sizes() else {
                return false;
            };
            let widths = [widths.favorites, widths.inspector];
            let shown = [saved.favorites_visible(), saved.inspector_visible()];
            !shown[pane] && (widths[pane] - before[pane]).abs() <= 1.0
        });
        if usable.is_some() {
            assert_ne!(workspace.saved_panes, (true, true));
            render(
                &mut workspace,
                vec![egui::Event::PointerMoved(from_edge(minimum + 35.0))],
            );
            assert!(
                !visible(&workspace)[pane],
                "Pane reopened after the button was released"
            );
        }
        context.all_styles_mut(|style| style.animation_time = 0.0);
        workspace.dispatch_command(command.clone(), &context);
        render(&mut workspace, vec![]);
        assert_eq!(visible(&workspace), [true, true]);
        assert!((sizes(&workspace)[pane] - before[pane]).abs() <= 1.0);
        assert!((sizes(&workspace)[1 - pane] - before[1 - pane]).abs() <= 1.0);

        for duration in [0.0, 0.25].into_iter().filter(|_| usable.is_some()) {
            render(&mut workspace, vec![egui::Event::PointerMoved(divider)]);
            render(&mut workspace, vec![button(divider, true)]);
            render(
                &mut workspace,
                vec![egui::Event::PointerMoved(past_minimum)],
            );
            assert!(!visible(&workspace)[pane]);

            context.all_styles_mut(|style| style.animation_time = duration);
            workspace.dispatch_command(command.clone(), &context);
            for _ in 0..24 {
                render(&mut workspace, vec![]);
            }
            assert!(visible(&workspace)[pane], "The show command must take over");
            assert!(
                (workspace.native_side_pane_widths()[pane] - before[pane]).abs() <= 1.0,
                "The old drag must not resize a pane reopened by a command",
            );
            render(&mut workspace, vec![button(past_minimum, false)]);
            assert_eq!(visible(&workspace), [true, true]);
        }
    }
}

#[test]
fn reopening_hidden_panes_after_restart_keeps_the_saved_sizes() {
    let folder = Folder::new();
    arcforge_core::settings::update(&folder.settings(), |settings| {
        settings.set_favorites_visible(false);
        settings.set_inspector_visible(false);
        settings.set_pane_sizes(arcforge_core::settings::PaneSizes {
            favorites: 160.0,
            inspector: 280.0,
        });
    })
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(folder.settings(), &context);
    context.all_styles_mut(|style| style.animation_time = 0.0);
    frame(&context, &mut workspace);
    workspace.dispatch_command(WorkspaceCommand::ToggleFavorites, &context);
    workspace.dispatch_command(WorkspaceCommand::ToggleInspector, &context);
    frame(&context, &mut workspace);
    assert!((workspace.sidebar_width - 160.0).abs() <= 1.0);
    assert!((workspace.inspector_width - 280.0).abs() <= 1.0);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_files_material_tracks_the_divider_in_the_current_frame() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::new(None);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_titlebar_inset(70.0);

    let mut render = |width, events| {
        let mut edge = 0.0;
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 800.0),
            )),
            events,
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(2.0);
        ArchiveWorkspace::prepare_macos_pointer_input(&context, &input);
        let mut output = context.run_ui(input, |ui| {
            ArchiveWorkspace::finish_macos_pointer_input(ui.ctx());
            workspace.show(ui);
            edge = ui.cursor().left();
        });
        output.textures_delta.clear();
        assert!(
            (workspace.native_favorites_width - edge).abs() <= 0.25,
            "AppKit got {} while the Files divider was at {edge}",
            workspace.native_favorites_width
        );
        edge
    };

    let before = render(1280.0, vec![]);
    let divider = egui::pos2(before, 320.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    render(1280.0, vec![egui::Event::PointerMoved(divider)]);
    render(1280.0, vec![button(divider, true)]);
    for offset in [-1.5, -2.5, -10.5, -24.0, -4.5, 23.5] {
        let cursor = divider + egui::vec2(offset, 0.0);
        let edge = render(1280.0, vec![egui::Event::PointerMoved(cursor)]);
        assert!((edge - cursor.x).abs() <= 1.0, "{edge} vs {cursor:?}");
    }
    let release = divider + egui::vec2(23.5, 0.0);
    let resting = render(1280.0, vec![button(release, false)]);
    assert!(render(740.0, vec![]) < resting);
    assert!((render(1280.0, vec![]) - resting).abs() <= 1.0);

    let mut edge = resting;
    for _ in 0..2 {
        let start = egui::pos2(edge, divider.y);
        render(1280.0, vec![egui::Event::PointerMoved(start)]);
        render(1280.0, vec![button(start, true)]);
        let end = start + egui::vec2(-1.5, 0.0);
        render(1280.0, vec![egui::Event::PointerMoved(end)]);
        edge = render(1280.0, vec![button(end, false)]);
        assert!((edge - end.x).abs() <= 1.0, "short drag released at {edge}");
    }

    context.all_styles_mut(|style| style.animation_time = 0.0);
    let click = egui::pos2(edge, divider.y);
    render(1280.0, vec![button(click, true)]);
    render(1280.0, vec![button(click, false)]);
    assert!(
        (render(1280.0, vec![]) - edge).abs() <= 1.0,
        "one click after a drag must leave the pane open"
    );
    let second = click + egui::vec2(1.5, 0.0);
    render(1280.0, vec![egui::Event::PointerMoved(second)]);
    render(1280.0, vec![button(second, true)]);
    render(
        1280.0,
        vec![
            button(second, false),
            egui::Event::PointerMoved(second + egui::vec2(2.0, 0.0)),
        ],
    );
    assert_eq!(
        render(1280.0, vec![]),
        0.0,
        "a real double-click still closes the pane"
    );
}

#[test]
fn toggling_side_panes_animates_the_archive_viewport() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    let bounds = |workspace: &mut ArchiveWorkspace, time| {
        let mut archive = None;
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(time),
                ..Default::default()
            },
            |ui| {
                workspace.show(ui);
                // The scrollable table can extend beyond the animated pane boundaries.
                archive = Some(ui.cursor().x_range());
            },
        );
        output.textures_delta.clear();
        archive.expect("archive viewport")
    };
    let toggle = |workspace: &mut ArchiveWorkspace| {
        workspace.dispatch_command(WorkspaceCommand::ToggleFavorites, &context);
        workspace.dispatch_command(WorkspaceCommand::ToggleInspector, &context);
    };
    let open = bounds(&mut workspace, 0.0);
    #[cfg(feature = "native-capture")]
    assert!(workspace.capture_panes_settled());
    toggle(&mut workspace);
    #[cfg(feature = "native-capture")]
    assert!(!workspace.capture_panes_settled());
    bounds(&mut workspace, 0.05);
    let closing = bounds(&mut workspace, 0.10);
    #[cfg(feature = "native-capture")]
    assert!(!workspace.capture_panes_settled());
    toggle(&mut workspace);
    let turn = bounds(&mut workspace, 0.12);
    assert_eq!(closing, turn);
    let reversing = bounds(&mut workspace, 0.14);
    assert!(closing.min < reversing.min && reversing.min < open.min);
    assert!(open.max < reversing.max && reversing.max < closing.max);
    assert!((reversing.min - closing.min) < open.min / 4.0);

    toggle(&mut workspace);
    let closing = bounds(&mut workspace, 0.17);
    bounds(&mut workspace, 0.25);
    let closed = bounds(&mut workspace, 0.4);
    assert!(closed.min < closing.min && closing.min < open.min);
    assert!(open.max < closing.max && closing.max < closed.max);

    toggle(&mut workspace);
    let first_opening = bounds(&mut workspace, 0.45);
    assert_eq!(first_opening, closed);
    let opening = bounds(&mut workspace, 0.48);
    bounds(&mut workspace, 0.55);
    let reopened = bounds(&mut workspace, 0.7);
    #[cfg(feature = "native-capture")]
    assert!(workspace.capture_panes_settled());
    assert!(closed.min < opening.min && opening.min < open.min);
    assert!(open.max < opening.max && opening.max < closed.max);
    assert_eq!(open, reopened);

    context.all_styles_mut(|style| style.animation_time = 0.0);
    toggle(&mut workspace);
    assert_eq!(closed, bounds(&mut workspace, 0.72));
}

#[cfg(target_os = "macos")]
#[test]
fn narrow_mac_names_with_the_same_label_show_the_correct_tooltip() {
    let names = [
        "Report number 1 with a long name.txt",
        "Report number 2 with a long name.txt",
    ];
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(names[0].as_bytes(), b"one"), (names[1].as_bytes(), b"two")]),
    )
    .unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    context.all_styles_mut(|style| {
        style.animation_time = 0.0;
        style.interaction.tooltip_delay = 0.0;
        style.interaction.show_tooltips_only_when_still = false;
    });
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    context.set_zoom_factor(2.0);
    let mut time = 0.0;
    let mut render = |workspace: &mut ArchiveWorkspace, position: Option<egui::Pos2>| {
        time += 0.2;
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(450.0, 400.0),
                )),
                time: Some(time),
                events: position
                    .map(egui::Event::PointerMoved)
                    .into_iter()
                    .collect(),
                ..Default::default()
            },
            |ui| workspace.show(ui),
        );
        output.textures_delta.clear();
        output
    };
    render(&mut workspace, None);
    let output = render(&mut workspace, None);
    assert!(workspace.favorites_names_only);
    let texts = painted_texts(&output);
    let label = texts
        .iter()
        .find(|text| text.starts_with('R') && text.contains('…'))
        .unwrap_or_else(|| panic!("Missing short names in {texts:?}"));
    let mut rows = painted_text_rects(&output, label);
    assert_eq!(rows.len(), 2, "{texts:?}");
    rows.sort_by(|a, b| a.0.top().total_cmp(&b.0.top()));
    assert!(
        names
            .iter()
            .all(|name| !texts.iter().any(|text| text == name))
    );
    for (index, (rect, clip)) in rows.into_iter().enumerate() {
        let pos = rect.intersect(clip).center();
        for _ in 0..3 {
            render(&mut workspace, Some(pos));
        }
        let hovered = painted_texts(&render(&mut workspace, Some(pos)));
        assert!(
            hovered.iter().any(|text| text == names[index]),
            "{hovered:?}"
        );
        assert!(!hovered.iter().any(|text| text == names[1 - index]));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn narrow_mac_names_keep_accents_and_joined_characters_with_their_base() {
    use unicode_segmentation::UnicodeSegmentation as _;

    let context = egui::Context::default();
    configure_style(&context);
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        for name in [
            "re\u{301}sume\u{301} du voyage a\u{300} Montre\u{301}al.pdf",
            "集合写真-👩‍👩‍👧‍👦-旅行記-🇯🇵.png",
            "किताब-2026-報告書-👩🏽‍💻.txt",
        ] {
            let boundaries = name
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .chain([name.len()])
                .collect::<Vec<_>>();
            let mut shortened = false;
            for width in (12..=320).step_by(2) {
                let shown = elide(ui, name, width as f32, NAME_ELISION);
                if shown == name {
                    break;
                }
                shortened = true;
                let (left, right) = shown.split_once('…').unwrap();
                assert!(name.starts_with(left) && name.ends_with(right));
                assert!(
                    boundaries.contains(&left.len())
                        && boundaries.contains(&(name.len() - right.len())),
                    "{name:?} split at {width} points as {shown:?}"
                );
            }
            assert!(shortened);
            assert_eq!(elide(ui, name, 2048.0, NAME_ELISION), name);
        }
    });
    output.textures_delta.clear();
}

#[cfg(target_os = "macos")]
#[test]
fn large_list_icons_keep_the_keyboard_row_above_the_footer() {
    let fixture = Fixture::new(b"unused.txt");
    let names = (0..14)
        .map(|i| format!("Report {i:02}.txt"))
        .collect::<Vec<_>>();
    let entries = names
        .iter()
        .map(|name| (name.as_bytes(), b"text".as_slice()))
        .collect::<Vec<_>>();
    let bytes = stored_zip_entries(&entries);
    fs::write(&fixture.path, &bytes).unwrap();
    for scale in [1.0, 2.0] {
        let context = egui::Context::default();
        configure_style(&context);
        context.set_pixels_per_point(scale);
        let mut workspace = opened_workspace(&fixture, &context);
        workspace.set_native_toolbar_attached(true);
        let last = RowKey::Entry(13);
        workspace.select_row_key(&last, egui::Modifiers::NONE, &context);
        finish_job(&mut workspace);
        let size = egui::vec2(1280.0, 446.0);
        let mut font_height = None;
        for (frame, large) in [(0, false), (2, true), (4, false)] {
            if frame != 0 {
                workspace.dispatch_command(WorkspaceCommand::ToggleLargeListIcons, &context);
            }
            native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
            let output = native_workspace_frame(&context, &mut workspace, size, frame + 1, vec![]);
            assert_eq!(context.pixels_per_point(), scale);
            assert_eq!(workspace.keyboard_row_key().as_ref(), Some(&last));
            assert!(workspace.row_selected(&last));
            let lane = &workspace.marquee_lanes[0];
            let (entry, icon) = workspace.quick_look_anchor.expect("visible file icon");
            assert_eq!(Some(entry), workspace.selected);
            assert_eq!(
                icon.size(),
                egui::Vec2::splat(if large { 32.0 } else { 16.0 })
            );
            assert!(lane.viewport.contains_rect(icon));
            let height = lane.footprint().height() / names.len() as f32;
            assert_eq!(height, if large { 36.0 } else { METRICS.list_row });
            let bottom = lane.footprint().bottom();
            assert!(
                bottom <= lane.viewport.bottom() + 0.5
                    && bottom - height >= lane.viewport.top() - 0.5,
                "large={large}, scale={scale}, row bottom {bottom} outside {:?}",
                lane.viewport
            );
            let label = painted_text_rects(&output, &names[13])
                .into_iter()
                .find(|(rect, clip)| {
                    lane.viewport.contains(rect.center()) && clip.contains_rect(*rect)
                })
                .expect("fully visible last filename in the archive list")
                .0;
            assert_eq!(*font_height.get_or_insert(label.height()), label.height());
        }
        // After scrolling away from the lead, changing the size must
        // neither bring that row back nor discard the current viewport.
        workspace.visible_rows = 0..5;
        workspace.set_large_list_icons(true, &context);
        assert_eq!(workspace.visible_rows, 0..5);
        assert_eq!(workspace.reveal_keyboard_row, None);
    }
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
}

#[test]
fn the_three_scrolled_lists_keep_their_rows_when_each_pane_slides() {
    let fixture = Fixture::new(b"unused.txt");
    let names: Vec<_> = (0..96).map(|i| format!("Report {i:02}.txt")).collect();
    let entries: Vec<_> = names
        .iter()
        .map(|name| (name.as_bytes(), b"text".as_slice()))
        .collect();
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(6), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.inspector_tab = 1;
    workspace.favorites_rows = (0..40)
        .map(|i| {
            let name = format!("Place {i:02}");
            files_row(
                &fixture.directory.join(&name),
                &name,
                0,
                FavoritesRowKind::Directory {
                    expanded: false,
                    count: None,
                },
            )
        })
        .collect();
    let mut tick = 0;
    let mut show = |workspace: &mut ArchiveWorkspace, events| {
        tick += 1;
        native_workspace_frame(&context, workspace, egui::vec2(1280.0, 406.0), tick, events)
    };
    let position = |output: &egui::FullOutput, label: &str| {
        let (rect, clip) =
            painted_text_rect(output, label).unwrap_or_else(|| panic!("missing {label}"));
        assert!(
            clip.contains(rect.center()),
            "clipped {label}: {rect:?} in {clip:?}"
        );
        rect.center()
    };
    // On Mac, the selected file comes before the archive card. Track a
    // visible property during the slide and reach the archive card below.
    #[cfg(target_os = "macos")]
    let labels = ["Place 04", "Report 05.txt", "Encryption"];
    #[cfg(not(target_os = "macos"))]
    let labels = ["Place 04", "Report 05.txt", "Encrypted entries"];
    // Let the toolbar and bottom strip settle before targeting the rows.
    for _ in 0..3 {
        show(&mut workspace, vec![]);
    }
    let mut output = show(&mut workspace, vec![]);
    let start = labels.map(|label| position(&output, label));
    // End each gesture and let all three scroll areas settle before
    // comparing the same painted rows across a close and reopen.
    let wheel = |delta, phase| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, delta),
        phase,
        source: egui::MouseWheelSource::Trackpad,
        modifiers: egui::Modifiers::NONE,
    };
    for point in start {
        show(
            &mut workspace,
            vec![
                egui::Event::PointerMoved(point),
                wheel(0.0, egui::TouchPhase::Start),
            ],
        );
        show(&mut workspace, vec![wheel(-64.0, egui::TouchPhase::Move)]);
        show(&mut workspace, vec![wheel(0.0, egui::TouchPhase::End)]);
    }
    for _ in 0..10 {
        output = show(&mut workspace, vec![]);
    }
    let scrolled = labels.map(|label| position(&output, label));
    let idle = show(&mut workspace, vec![]);
    assert_eq!(
        scrolled,
        labels.map(|label| position(&idle, label)),
        "scroll has not settled"
    );
    for (before, after) in start.into_iter().zip(scrolled) {
        assert!(
            before.y > after.y + 10.0,
            "list did not scroll: {before:?} -> {after:?}"
        );
    }
    let widths = workspace.native_side_pane_widths();
    let selected = workspace.selected_keys();
    assert_eq!(selected, [RowKey::Entry(6)]);
    for (index, command) in [
        WorkspaceCommand::ToggleFavorites,
        WorkspaceCommand::ToggleInspector,
    ]
    .into_iter()
    .enumerate()
    {
        for visible in [false, true] {
            workspace.dispatch_command(command.clone(), &context);
            for _ in 0..5 {
                output = show(&mut workspace, vec![]);
                assert_eq!(workspace.selected_keys(), selected);
                assert_eq!(position(&output, labels[1]).y, scrolled[1].y);
            }
            let mut expected = widths;
            if !visible {
                expected[index] = 0.0;
            }
            assert_eq!(workspace.native_side_pane_widths(), expected);
        }
        assert_eq!(labels.map(|label| position(&output, label)), scrolled);
    }
    #[cfg(target_os = "macos")]
    {
        show(
            &mut workspace,
            vec![
                egui::Event::PointerMoved(scrolled[2]),
                wheel(0.0, egui::TouchPhase::Start),
            ],
        );
        show(&mut workspace, vec![wheel(-350.0, egui::TouchPhase::Move)]);
        show(&mut workspace, vec![wheel(0.0, egui::TouchPhase::End)]);
        for _ in 0..10 {
            output = show(&mut workspace, vec![]);
        }
        position(&output, "Encrypted entries");
        assert_eq!(workspace.selected_keys(), selected);
    }
}

#[test]
fn side_pane_contents_stay_attached_to_their_window_edges_during_motion() {
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = ArchiveWorkspace {
        favorites_rows: vec![FavoritesRow {
            root_id: egui::Id::NULL,
            path: PathBuf::from("Sample location"),
            label: "Sample location".into(),
            depth: 0,
            kind: FavoritesRowKind::Directory {
                expanded: false,
                count: None,
            },
            status: None,
        }],
        ..Default::default()
    };
    workspace.set_native_toolbar_attached(true);
    let size = egui::vec2(1280.0, 800.0);
    let open = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let (open_favorites, open_clip) =
        painted_text_rect(&open, "Sample location").expect("Files row");
    workspace.dispatch_command(WorkspaceCommand::ToggleFavorites, &context);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let closing = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let (closing_favorites, closing_clip) = painted_text_rect(&closing, "Sample location")
        .expect("Files keeps its full label during the first half of close");
    assert_eq!(open_favorites.left(), closing_favorites.left());
    assert!(closing_clip.right() < open_clip.right());
    assert!(closing_clip.intersects(closing_favorites));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_folder_overview_samples_visible_images_without_losing_hidden_totals() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Art/.private.png", b"hidden"),
            (b"Art/a.png", b"one"),
            (b"Art/b.png", b"other"),
            (b"Art/sub/c.jpg", b"four"),
            (b"Art/sub/notes.txt", b"two"),
            (b"Artist/d.png", b"outside"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let document = fixture.document();
    let mut workspace = ArchiveWorkspace {
        document: Some(document.clone()),
        selected_folder: Some("Art/".to_owned()),
        ..Default::default()
    };
    workspace.mark_row(&RowKey::Folder("Art/".into()), true);
    let paint = |workspace: &mut ArchiveWorkspace| {
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(260.0);
            workspace.inspector_overview(ui, &document);
        });
        output.textures_delta.clear();
        painted_texts(&output)
    };
    let hidden = paint(&mut workspace);
    for expected in ["Art", "3 sample images", "21 bytes", "5"] {
        assert!(
            hidden.iter().any(|label| label == expected),
            "{expected}: {hidden:?}"
        );
    }
    workspace.applied_list_order.show_hidden = true;
    assert!(
        paint(&mut workspace)
            .iter()
            .any(|label| label == "4 sample images")
    );
    workspace.source_changed = true;
    assert!(
        !paint(&mut workspace)
            .iter()
            .any(|label| label.contains("sample images"))
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_overview_summarizes_the_entire_selection() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Illustrations/Alpine lake.png", b"one"),
            (b"Illustrations/Blue hour.png", b"second"),
            (b"Illustrations/First light.png", b"12345"),
            (b"Other/Notes.txt", b"four"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let document = fixture.document();
    let mut workspace = ArchiveWorkspace {
        document: Some(document.clone()),
        selected: Some(2),
        ..Default::default()
    };
    for id in 0..3 {
        workspace.mark_row(&RowKey::Entry(id), true);
    }
    let paint = |workspace: &mut ArchiveWorkspace| {
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(320.0);
            workspace.inspector_overview(ui, &document);
        });
        output.textures_delta.clear();
        painted_texts(&output)
    };
    let overview = paint(&mut workspace);
    for expected in [
        "3 Items",
        "Alpine lake.png",
        "Blue hour.png",
        "First light.png",
        "14 B",
        "Illustrations",
    ] {
        assert!(
            overview.iter().any(|label| label == expected),
            "{expected}: {overview:?}"
        );
    }
    workspace.mark_row(&RowKey::Entry(3), true);
    let mixed = paint(&mut workspace);
    for expected in ["4 Items", "18 B", "Multiple folders"] {
        assert!(
            mixed.iter().any(|label| label == expected),
            "{expected}: {mixed:?}"
        );
    }
    workspace.clear_selection();
    let empty = paint(&mut workspace);
    assert!(empty.iter().any(|label| label == "Archive info"));
    assert!(!empty.iter().any(|label| label == "4 Items"));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_selection_count_appears_only_once_above_the_status_strip() {
    let fixture = Fixture::new(b"Notes.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        native_toolbar_attached: true,
        document: Some(fixture.document()),
        status: "Data verified".into(),
        ..Default::default()
    };
    workspace.mark_row(&RowKey::Entry(0), true);
    let render = |workspace: &mut ArchiveWorkspace| {
        let mut output = context.run_ui(Default::default(), |ui| workspace.status_bar(ui));
        output.textures_delta.clear();
        painted_texts(&output)
    };
    let status = render(&mut workspace);
    assert!(status.iter().any(|label| label == "Data verified"));
    assert!(!status.iter().any(|label| label == "1 selected"));
    assert_eq!(workspace.native_archive_selection().unwrap().0, 1);
    workspace.native_toolbar_attached = false;
    assert!(
        render(&mut workspace)
            .iter()
            .any(|label| label == "1 selected")
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_path_bar_counts_records_but_sums_overlapping_subtrees_only_once() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"A/sub/photo.png", b"one"),
            (b"A/sub/photo.png", b"two!"),
            (b"A/notes", b"ok"),
            (b"AA/photo.png", b"three"),
        ]),
    )
    .unwrap();
    let mut workspace = ArchiveWorkspace {
        document: Some(fixture.document()),
        ..Default::default()
    };
    assert_eq!(workspace.native_archive_selection(), None);
    workspace.mark_row(&RowKey::Entry(0), true);
    assert_eq!(
        workspace.native_archive_selection(),
        Some((1, Some("3 B".into())))
    );
    workspace.mark_row(&RowKey::Entry(1), true);
    assert_eq!(
        workspace.native_archive_selection(),
        Some((2, Some("7 B".into())))
    );
    workspace.mark_row(&RowKey::Folder("A/sub/".into()), true);
    workspace.mark_row(&RowKey::Folder("A/".into()), true);
    workspace.mark_row(&RowKey::Entry(3), true);
    assert_eq!(
        workspace.native_archive_selection(),
        Some((5, Some("14 B".into())))
    );
    workspace.mark_row(&RowKey::Entry(92), true);
    assert_eq!(workspace.native_archive_selection(), Some((6, None)));
    workspace.clear_selection();
    assert_eq!(workspace.native_archive_selection(), None);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_path_bar_includes_staged_copies_in_the_displayed_size() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let size = workspace.document.as_ref().unwrap().entry(0).unwrap().size;
    workspace.copy_items(vec![RowKey::Entry(0)], "Archive".into(), &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.native_archive_selection(),
        Some((1, Some(format_bytes(size))))
    );
    workspace.mark_row(&RowKey::Entry(0), true);
    assert_eq!(
        workspace.native_archive_selection(),
        Some((2, Some(format_bytes(size * 2))))
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_omits_the_idle_status_strip_but_keeps_actionable_state() {
    let mut workspace = ArchiveWorkspace::default();
    assert!(!workspace.status_bar_visible());
    workspace.status = "Tested fixture.zip: all entries are intact.".into();
    assert!(!workspace.status_bar_visible());
    workspace.error = Some("The archive could not be opened.".into());
    assert!(workspace.status_bar_visible());
}

#[test]
fn compact_status_stays_visible_beside_the_version_with_a_selection() {
    let context = egui::Context::default();
    let message = "Previewed 7782 bytes · Data verified · A longer status message must fit.";
    let mut workspace = ArchiveWorkspace {
        status: message.into(),
        selected_folders: BTreeSet::from(["Photos/".into()]),
        ..Default::default()
    };
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(375.0, 275.0));
    let mut render = || {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| workspace.status_bar(ui),
        );
        output.textures_delta.clear();
        output
    };
    render();
    let output = render();
    let (version, version_clip) =
        painted_text_rect(&output, &format!("ArcForge {VERSION}")).expect("version label");
    let (selection, selection_clip) = painted_text_rect(&output, "1 selected").expect("selection");
    let (status, status_clip) = painted_text_rect(&output, message).expect("status message");
    for (rect, clip) in [
        (version, version_clip),
        (selection, selection_clip),
        (status, status_clip),
    ] {
        assert!(
            screen.intersect(clip).contains_rect(rect),
            "status strip text must be visible: {rect:?} {clip:?}"
        );
    }
    assert!(status.right() < version.left(), "{status:?} {version:?}");
    assert!(
        (status.center().y - version.center().y).abs() <= 2.0,
        "status and version must share a row: {status:?} {version:?}"
    );
    assert!(version.bottom() >= screen.bottom() - 15.0, "{version:?}");
}

#[test]
fn compact_files_keeps_rows_above_search_and_puts_actions_in_the_menu() {
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = ArchiveWorkspace {
        show_sidebar: true,
        show_inspector: true,
        sidebar_width: 220.0,
        favorites_rows: vec![FavoritesRow {
            root_id: egui::Id::NULL,
            path: PathBuf::from("Desk"),
            label: "Desk".into(),
            depth: 0,
            kind: FavoritesRowKind::Directory {
                expanded: false,
                count: None,
            },
            status: None,
        }],
        ..Default::default()
    };
    let size = egui::vec2(375.0, 275.0);
    for frame in 0..2 {
        native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
    }
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let tree = output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("accessibility tree");
    let bounds = |label| {
        tree.nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))
            .and_then(|(_, node)| node.bounds())
            .unwrap_or_else(|| panic!("missing {label}"))
    };
    let (row, clip) = painted_text_rect(&output, "Desk").expect("first Files row");
    let search = bounds("Search Files");
    assert!(
        clip.bottom() <= search.y0 as f32,
        "{row:?} {clip:?} {search:?}"
    );
    assert!(
        clip.y_range().contains(row.top()) && clip.y_range().contains(row.bottom()),
        "a file row must fit above the controls: {row:?} {clip:?}"
    );
    let actions = bounds("Files actions");
    let divider = workspace.native_side_pane_widths()[0];
    assert!(actions.x1 <= f64::from(divider) && actions.y0 >= search.y1);

    workspace.set_native_context_menus(true);
    let button = egui::pos2(
        ((actions.x0 + actions.x1) / 2.0) as f32,
        ((actions.y0 + actions.y1) / 2.0) as f32,
    );
    for (frame, pressed) in [(3, true), (4, false)] {
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame,
            vec![
                egui::Event::PointerMoved(button),
                egui::Event::PointerButton {
                    pos: button,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    let menu = workspace.take_context_menu().expect("compact Files menu");
    assert!(workspace.windows_menu_trigger().unwrap().contains(button));
    let actions = menu
        .entries
        .iter()
        .filter_map(|entry| match entry {
            MenuEntry::Item { title, enabled, .. } => Some((title.clone(), *enabled)),
            _ => None,
        })
        .collect::<Vec<_>>();
    // Windows writes the menu in sentence case (#502).
    assert_eq!(
        actions,
        [
            ("Refresh Folder", false),
            ("Pin Folder to Sidebar", true),
            ("Unpin Folder", false),
            ("Rename Pinned Folder", false),
            ("Move Location Up", false),
            ("Move Location Down", false),
        ]
        .map(|(title, enabled)| (crate::new_archive::platform_case(title), enabled))
    );
    workspace.answer_context_menu(Some(1), &context);
    assert!(matches!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::Favorite)
    ));

    workspace.selected_place = Some(PathBuf::from("Desk"));
    workspace.open_compact_files_menu(egui::Rect::from_center_size(button, egui::vec2(20., 20.)));
    let busy_menu = workspace
        .take_context_menu()
        .expect("compact Files menu while busy");
    assert!(matches!(
        busy_menu.entry(0),
        Some(MenuEntry::Item {
            enabled: true,
            command: MenuCommand::Files(FilesAction::RefreshSelectedFolder),
            ..
        })
    ));
    assert!(
        busy_menu.entries[1..]
            .iter()
            .all(|entry| matches!(entry, MenuEntry::Item { enabled: false, .. }))
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_side_panes_use_appkit_motion_timing() {
    let context = egui::Context::default();
    configure_style(&context);
    assert_eq!(context.global_style().animation_time, 0.25);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_favorites_use_betterzip_row_density() {
    assert_eq!(METRICS.sidebar_row, 24.0);
}

#[test]
fn a_zoomed_compact_workspace_reserves_archive_space_and_restores_pane_widths() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.select_row(0, egui::Modifiers::NONE);
    let selected = workspace.selected.expect("fixture entry selected");
    let mut preferred = Some([("favorites", 450.0), ("inspector", 740.0)]);
    let mut frame = |workspace: &mut ArchiveWorkspace, window_width, zoom| {
        context.set_zoom_factor(zoom);
        let size = egui::vec2(window_width, 800.0) / zoom;
        // A zoom change takes effect on the next pass. Give the window the
        // same logical bounds on the following pass, as winit does.
        let mut archive = None;
        for _ in 0..2 {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ui| {
                    if let Some(widths) = preferred.take() {
                        for (name, width) in widths {
                            let id = ui.scope_id().with(name);
                            let outer_rect = egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(width, size.y),
                            );
                            ui.ctx().data_mut(|data| {
                                data.insert_persisted(id, egui::PanelState { outer_rect });
                            });
                        }
                    }
                    workspace.show(ui);
                    // The side panels advance the workspace's left and
                    // right cursors. The horizontally scrollable table itself
                    // can be wider than the visible region between them.
                    archive = Some(ui.cursor().x_range());
                },
            );
            output.textures_delta.clear();
        }
        archive.expect("archive viewport")
    };

    let wide = frame(&mut workspace, 1600.0, 1.0);
    assert!((wide.span() - 410.0).abs() <= 2.0, "{wide:?}");
    let compact = frame(&mut workspace, 900.0, 2.0);
    assert!(compact.span() >= 280.0, "{compact:?}");
    assert_eq!(workspace.selected, Some(selected));
    assert_eq!(frame(&mut workspace, 1600.0, 1.0), wide);
}

#[test]
fn archive_breadcrumbs_fit_beside_the_view_and_staged_filter_controls() {
    let folder = "A folder with a deliberately long name in the archive";
    let mut fixture = Fixture::new(format!("{folder}/guide.txt").as_bytes());
    let name = "A long archive name for the compact breadcrumb layout regression.zip";
    let path = fixture.path.with_file_name(name);
    fs::rename(&fixture.path, &path).unwrap();
    fixture.path = path;
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.folder = Some(format!("{folder}/"));
    workspace.applied_show_changes = true;
    let document = workspace.document.clone().unwrap();

    for width in [168.0, 245.0, 620.0] {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 120.0),
                )),
                ..Default::default()
            },
            |ui| workspace.navigation_bar(ui, &document),
        );
        output.textures_delta.clear();
        let text = |value| {
            let (bounds, clip) = painted_text_rect(&output, value).expect(value);
            let visible = bounds.intersect(clip);
            assert!(
                visible.width() > 5.0,
                "{value} is clipped at {width} points"
            );
            visible
        };
        let (archive, folder, show_all, view) =
            (text(name), text(folder), text("Show All"), text("Outline"));
        assert!(
            archive.right() <= folder.left(),
            "archive and folder overlap at {width} points"
        );
        assert!(
            !folder.intersects(show_all),
            "breadcrumb {folder:?} and Show All {show_all:?} overlap at {width} points"
        );
        assert!(
            show_all.right() <= view.left(),
            "Show All and Outline overlap at {width} points"
        );
    }
}

fn portable_path_frame(
    context: &egui::Context,
    workspace: &mut ArchiveWorkspace,
    width: f32,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let document = workspace.document.clone().unwrap();
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 100.0),
            )),
            events,
            ..Default::default()
        },
        |ui| workspace.portable_archive_path(ui, &document),
    );
    output.textures_delta.clear();
    output
}

#[test]
fn the_portable_path_identifies_the_selected_entry_and_opens_a_parent_on_click() {
    let fixture = Fixture::new(b"Documents/Notes/Guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::List, &context);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    let mut frame = |width, events| portable_path_frame(&context, &mut workspace, width, events);
    let output = frame(440.0, vec![]);
    let crumb = |name| {
        let (label, clip) = painted_text_rect(&output, name).expect(name);
        assert!(clip.intersects(label), "breadcrumb {name} was clipped");
        label.center()
    };
    let root = crumb("fixture.zip");
    let documents = crumb("Documents");
    let notes = crumb("Notes");
    let guide = crumb("Guide.txt");
    assert!(root.x < documents.x && documents.x < notes.x && notes.x < guide.x);
    frame(160.0, vec![]);
    frame(440.0, vec![]);
    let restored = frame(440.0, vec![]);
    let (label, clip) = painted_text_rect(&restored, "Notes").expect("parent after widening");
    let parent = label.intersect(clip);
    assert!(parent.is_positive());
    let notes = parent.center();
    frame(440.0, vec![egui::Event::PointerMoved(notes)]);
    for pressed in [true, false] {
        frame(
            440.0,
            vec![
                egui::Event::PointerMoved(notes),
                egui::Event::PointerButton {
                    pos: notes,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert_eq!(workspace.folder.as_deref(), Some("Documents/Notes/"));
    #[cfg(target_os = "macos")]
    {
        assert_eq!(workspace.history.steps(), [None]);
        finish_job(&mut workspace);
        assert_eq!(workspace.applied_folder, workspace.folder);
    }
    assert_eq!(
        workspace.history.steps(),
        [None, Some("Documents/Notes/".into())]
    );
}

#[test]
fn a_new_selection_reveals_its_path_after_the_user_scrolls_to_an_ancestor() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Documents/Articles/Notes/Guide.txt", b"guide"),
            (b"Documents/Articles/Notes/Manual.txt", b"manual"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::List, &context);
    finish_job(&mut workspace);
    let width = 140.0;
    let visible = |output: &egui::FullOutput, name| {
        painted_text_rect(output, name).is_some_and(|(label, clip)| clip.contains_rect(label))
    };

    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    portable_path_frame(&context, &mut workspace, width, vec![]);
    let selected = portable_path_frame(&context, &mut workspace, width, vec![]);
    assert!(
        visible(&selected, "Guide.txt"),
        "{:?}",
        painted_text_rect(&selected, "Guide.txt")
    );
    portable_path_frame(
        &context,
        &mut workspace,
        width,
        vec![
            egui::Event::PointerMoved(egui::pos2(60.0, 10.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(350.0, 0.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Trackpad,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let mut ancestors = portable_path_frame(&context, &mut workspace, width, vec![]);
    for _ in 0..15 {
        ancestors = portable_path_frame(&context, &mut workspace, width, vec![]);
    }
    assert!(visible(&ancestors, "fixture.zip"));
    assert!(!visible(&ancestors, "Guide.txt"));

    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::NONE, &context);
    portable_path_frame(&context, &mut workspace, width, vec![]);
    let selected = portable_path_frame(&context, &mut workspace, width, vec![]);
    assert!(visible(&selected, "Manual.txt"));
}

#[test]
fn the_list_view_chosen_last_opens_the_next_archive() {
    let folder = Folder::new();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(folder.settings(), &context);
    assert_eq!(workspace.view_mode, ViewMode::Outline);
    workspace.dispatch_command(WorkspaceCommand::ViewFlat, &context);
    assert_eq!(workspace.view_mode, ViewMode::List);
    wait_for_settings(&folder.settings(), |settings| {
        settings.list_view() == arcforge_core::settings::ListView::List
    });

    let mut again = restarted(&folder);
    assert_eq!(again.view_mode, ViewMode::List);
    // Opening or reverting a document starts in it rather than in Outline.
    again.view_mode = ViewMode::Outline;
    again.reset_document_view();
    assert_eq!(again.view_mode, ViewMode::List);
    assert_eq!(again.applied_view_mode, ViewMode::List);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_text_rasterization_stays_coretext_like_across_backing_scales() {
    use egui::epaint::FontColorTransferFunction as Transfer;

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    for (native_scale, zoom) in [(1.0, 1.0), (2.0, 1.0), (1.0, 2.0)] {
        context.set_zoom_factor(zoom);
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(native_scale);
        let mut output = context.run_ui(input, |ui| workspace.show(ui));
        output.textures_delta.clear();

        for (theme, expected) in [
            (egui::Theme::Light, Transfer::Off),
            (egui::Theme::Dark, Transfer::DARK_MODE_DEFAULT),
        ] {
            let options = context.style_of(theme).visuals.text_options;
            assert_eq!(options.color_transfer_function, expected);
            assert!(!options.font_hinting);
            assert!(options.subpixel_binning);
        }
    }
}

#[test]
fn a_window_size_is_saved_for_the_next_launch() {
    let folder = Folder::new();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(folder.settings(), &context);
    let size = WindowSize {
        width: 1000.0,
        height: 650.0,
        maximized: true,
    };
    workspace.save_window_size(size, &context);
    drop(workspace);
    assert_eq!(
        Settings::load(&folder.settings()).unwrap().window_size(),
        Some(size)
    );

    // A file that cannot be read keeps the error that says so.
    fs::write(folder.settings(), b"{\"window\": ").unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(folder.settings(), &context);
    let status = workspace.status.clone();
    workspace.save_window_size(size, &context);
    frame(&context, &mut workspace);
    assert_eq!(workspace.status, status);
    assert!(workspace.settings_saver.is_none());
}
