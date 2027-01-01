//! The Help menu (#148): diagnostics without personal data, and the
//! settings file shown in the platform's file manager.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;
use crate::{Desktop, HelpItem};

/// A file manager that records what it was asked to show.
#[derive(Default)]
struct FakeDesktop {
    revealed: Mutex<Vec<PathBuf>>,
    #[cfg(target_os = "macos")]
    copies: Mutex<Vec<String>>,
    #[cfg(target_os = "macos")]
    reject: std::sync::atomic::AtomicBool,
    setup_probe: Option<fn() -> Vec<String>>,
}

impl Desktop for FakeDesktop {
    fn reveal(&self, path: &Path) -> Result<(), String> {
        self.revealed.lock().unwrap().push(path.to_owned());
        Ok(())
    }

    fn system(&self) -> String {
        "TestOS 1.2".into()
    }

    #[cfg(target_os = "macos")]
    fn copy_support_report(&self, report: &str) -> bool {
        if self.reject.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        self.copies.lock().unwrap().push(report.to_owned());
        true
    }

    #[cfg(target_os = "macos")]
    fn pasteboard_revision(&self) -> Option<isize> {
        isize::try_from(self.copies.lock().unwrap().len()).ok()
    }

    #[cfg(target_os = "macos")]
    fn renderer_name(&self) -> &'static str {
        "eframe wgpu (Metal)"
    }

    fn desktop_setup_probe(&self) -> Option<fn() -> Vec<String>> {
        self.setup_probe
    }

    fn trash(&self, _: Option<raw_window_handle::RawWindowHandle>) -> crate::TrashFile {
        Box::new(|_| Err("no Trash in tests".into()))
    }
}

fn wait_for_reveal(desktop: &FakeDesktop, count: usize) -> Vec<PathBuf> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let revealed = desktop.revealed.lock().unwrap().clone();
        if revealed.len() >= count || Instant::now() > deadline {
            return revealed;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn diagnostics_name_versions_and_changed_settings_but_no_paths_or_names() {
    // A sentinel in the archive's name, its folder and the settings path.
    let sentinel = "sentinel-7f3a";
    let fixture = Fixture::new(format!("{sentinel}-entry.txt").as_bytes());
    let named = fixture.directory.join(format!("{sentinel}.zip"));
    fs::rename(&fixture.path, &named).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(
        fixture.directory.join(sentinel).join("settings.json"),
        &context,
    );
    workspace.set_desktop(Arc::new(FakeDesktop::default()));
    workspace.open(named, &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some());
    workspace.set_appearance(Appearance::Dark, &context);

    let report = workspace.diagnostics(&context);
    assert!(!report.contains(sentinel), "{report}");
    assert!(
        !report.contains(&*fixture.directory.to_string_lossy()),
        "{report}"
    );
    let info = arcforge_core::application_info();
    assert!(
        report.starts_with(&format!("ArcForge {}", info.version)),
        "{report}"
    );
    assert!(report.contains("System: TestOS 1.2"), "{report}");
    assert!(report.contains("zip"), "the providers are listed: {report}");
    assert!(
        report.contains("Format records: ") && report.contains("offered: zip, zip64"),
        "the support records are summarized: {report}"
    );
    assert!(
        report.contains("changed from the defaults: appearance dark"),
        "{report}"
    );

    workspace.dispatch_command(WorkspaceCommand::Help(HelpItem::CopyDiagnostics), &context);
    assert!(
        workspace.status.contains("Review them"),
        "{}",
        workspace.status
    );
}

#[test]
fn desktop_setup_checks_the_platform_off_the_event_loop() {
    fn setup() -> Vec<String> {
        vec!["ZIP Open With is unavailable. Reinstall the desktop package.".into()]
    }

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let desktop = std::sync::Arc::new(FakeDesktop {
        setup_probe: Some(setup),
        ..Default::default()
    });
    workspace.set_desktop(desktop.clone());
    workspace.dispatch_command(WorkspaceCommand::Help(HelpItem::DesktopSetup), &context);
    assert!(workspace.status.contains("Checking desktop setup"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while workspace.desktop_setup_result().is_none() && Instant::now() < deadline {
        workspace.poll_desktop_setup();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        workspace.desktop_setup_result(),
        Some("ZIP Open With is unavailable. Reinstall the desktop package.")
    );

    workspace.set_native_alerts(Box::new(|alert, _| {
        assert_eq!(alert.question, "Desktop Setup");
        assert_eq!(alert.actions[0].label, "Copy Report");
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        workspace.service_desktop_setup(&NoNativeParent, ui.ctx());
    });
    output.textures_delta.clear();
    #[cfg(target_os = "macos")]
    {
        assert_eq!(
            *desktop.copies.lock().unwrap(),
            ["ZIP Open With is unavailable. Reinstall the desktop package."]
        );
        assert!(
            !output
                .platform_output
                .commands
                .iter()
                .any(|command| matches!(command, egui::OutputCommand::CopyText(_)))
        );
        assert!(workspace.status.contains("report copied"));
    }
    #[cfg(not(target_os = "macos"))]
    assert!(output.platform_output.commands.iter().any(|command| {
        matches!(command, egui::OutputCommand::CopyText(report)
            if report == "ZIP Open With is unavailable. Reinstall the desktop package.")
    }));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_hex_never_replaces_a_newer_pasteboard_write() {
    let fixture = Fixture::new(b"Notes.txt");
    let context = egui::Context::default();
    context.set_embed_viewports(true);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    let desktop = Arc::new(FakeDesktop::default());
    workspace.set_desktop(desktop.clone());
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(2), &context);
    workspace.dispatch_command(WorkspaceCommand::CopyInspectorHex, &context);
    assert!(workspace.inspector_hex.copy.is_some());
    assert!(desktop.copy_support_report("From another app"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while workspace.inspector_hex.copy.is_some() {
        assert!(Instant::now() < deadline);
        workspace.poll_background(&context);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        desktop.copies.lock().unwrap().as_slice(),
        ["From another app"]
    );
    assert_eq!(workspace.copy_notice(), None);
    workspace.dispatch_command(WorkspaceCommand::OpenPreviewWindow, &context);
    let size = egui::vec2(1280.0, 700.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let mut frame = 2;
    for intervening_write in [true, false] {
        workspace.dispatch_command(WorkspaceCommand::SelectAllPreview, &context);
        if intervening_write {
            // Hold the window's next poll until the other document has copied.
            workspace.preview_hex_copy = PendingHexCopy::start(
                Arc::clone(&workspace.preview.as_ref().unwrap().preview.bytes),
                &context,
                Some(desktop.as_ref()),
            );
            assert!(workspace.preview_hex_copy.is_some());
            assert!(desktop.copy_support_report("Another document"));
        } else {
            workspace.dispatch_command(WorkspaceCommand::CopyPreview, &context);
        }
        loop {
            frame += 1;
            let output = native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
            assert!(
                !output
                    .platform_output
                    .commands
                    .iter()
                    .any(|cmd| matches!(cmd, egui::OutputCommand::CopyText(_)))
            );
            if workspace.preview_hex_copy.is_none() {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let copies = desktop.copies.lock().unwrap();
        assert_eq!(&copies[..2], ["From another app", "Another document"]);
        if intervening_write {
            assert_eq!(copies.len(), 2);
        } else {
            assert_eq!(copies[2], workspace.preview.as_ref().unwrap().hex_row(0));
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_copies_all_hex_on_a_worker_and_drops_stale_replies() {
    let fixture = Fixture::new(b"Notes.txt");
    let data = b"Early morning.\n".repeat(5000);
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"Notes.txt", &data), (b"Other.txt", b"Other")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    let desktop = Arc::new(FakeDesktop::default());
    workspace.set_desktop(desktop.clone());
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(2), &context);
    let size = egui::vec2(1092.0, 666.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let button = workspace.native_hex_copy_control().expect("Copy All Hex");
    assert!(egui::Rect::from_min_size(egui::Pos2::ZERO, size).contains_rect(button));
    assert!(button.width() >= 108.0);
    assert!(!button.intersects(workspace.native_preview_control().unwrap()));
    assert!(painted_text_rect(&output, "00000008  72 6e 69 6e 67 2e 0a 45").is_some());
    let expected = jobs::format_preview_hex(&data, &CancellationToken::new()).unwrap();
    for rejected in [true, false] {
        desktop
            .reject
            .store(rejected, std::sync::atomic::Ordering::Relaxed);
        workspace.dispatch_command(WorkspaceCommand::CopyInspectorHex, &context);
        assert!(workspace.inspector_hex.copy.is_some());
        assert!(desktop.copies.lock().unwrap().is_empty());
        let deadline = Instant::now() + Duration::from_secs(5);
        while workspace.inspector_hex.copy.is_some() {
            assert!(Instant::now() < deadline);
            workspace.poll_background(&context);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            workspace.copy_notice(),
            Some(if rejected {
                "Copy failed"
            } else {
                "Hex copied"
            })
        );
    }
    assert_eq!(*desktop.copies.lock().unwrap(), [expected]);
    workspace.dispatch_command(WorkspaceCommand::CopyInspectorHex, &context);
    assert!(workspace.inspector_hex.copy.is_some());
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.poll_background(&context);
    assert!(workspace.inspector_hex.copy.is_none());
    workspace.dispatch_command(WorkspaceCommand::CopyInspectorHex, &context);
    assert!(workspace.inspector_hex.copy.is_some());
    workspace.source_changed = true;
    workspace.poll_background(&context);
    assert!(workspace.inspector_hex.copy.is_none());
    native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    assert!(workspace.native_hex_copy_control().is_none());
    assert_eq!(desktop.copies.lock().unwrap().len(), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_copies_the_inspector_digest_only_after_the_pasteboard_accepts_it() {
    use egui::accesskit::{Action, ActionRequest, Role, TreeId};
    use std::sync::atomic::Ordering;

    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Mac);
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_inspector = true;
    workspace.inspector_tab = 1;
    select_entry(&mut workspace, "guide.txt");
    let entry = workspace.hashable_selection().unwrap();
    let desktop = Arc::new(FakeDesktop::default());
    workspace.set_desktop(desktop.clone());
    workspace.run_menu_command(
        MenuCommand::ShowChecksum(ChecksumAlgorithm::Sha256),
        &context,
    );
    workspace.start_entry_hash(entry, &context);
    finish_job(&mut workspace);
    let digest = workspace.entry_hash(entry).unwrap().sha256.clone().unwrap();
    assert_eq!(digest.len(), 64);
    let size = egui::vec2(1280.0, 900.0);
    let first = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let button = first
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .into_iter()
        .find(|(_, node)| node.role() == Role::Button && node.label() == Some("Copy SHA-256"))
        .expect("enabled SHA-256 copy button")
        .0;
    for (frame, reject) in [(2, true), (3, false), (4, true)] {
        desktop.reject.store(reject, Ordering::Relaxed);
        let output = native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame,
            vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node: button,
                data: None,
            })],
        );
        assert_eq!(
            workspace.copy_notice(),
            Some(if reject {
                "Copy failed"
            } else {
                "SHA-256 copied"
            })
        );
        assert!(
            !output
                .platform_output
                .commands
                .iter()
                .any(|command| matches!(command, egui::OutputCommand::CopyText(_)))
        );
        assert_eq!(workspace.hashable_selection(), Some(entry));
        if frame == 2 {
            assert!(desktop.copies.lock().unwrap().is_empty());
        } else {
            assert_eq!(
                desktop.copies.lock().unwrap().as_slice(),
                std::slice::from_ref(&digest)
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_diagnostics_wait_for_a_pasteboard_write_without_changing_the_selection() {
    let fixture = Fixture::new(b"private-invoice.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    select_entry(&mut workspace, "private-invoice.txt");
    let selection = workspace.selected.unwrap();
    workspace.relative_dates = true;
    let copy = WorkspaceCommand::Help(HelpItem::CopyDiagnostics);
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        workspace.dispatch_command(copy.clone(), ui.ctx());
    });
    output.textures_delta.clear();
    assert!(!workspace.status.contains("copied"), "{}", workspace.status);
    assert!(
        workspace.status_bar_visible(),
        "No failure notice on an idle archive"
    );
    assert!(workspace.status.contains("clipboard") && workspace.status.contains("again"));
    assert!(
        !output
            .platform_output
            .commands
            .iter()
            .any(|c| matches!(c, egui::OutputCommand::CopyText(_)))
    );
    assert_eq!(workspace.selected, Some(selection));
    let desktop = Arc::new(FakeDesktop::default());
    workspace.set_desktop(desktop.clone());
    desktop
        .reject
        .store(true, std::sync::atomic::Ordering::Relaxed);
    workspace.dispatch_command(copy.clone(), &context);
    assert!(!workspace.status.contains("copied"));
    assert!(desktop.copies.lock().unwrap().is_empty());
    desktop
        .reject
        .store(false, std::sync::atomic::Ordering::Relaxed);
    let report = workspace.diagnostics(&context);
    assert!(report.contains("Renderer: eframe wgpu (Metal)"));
    assert!(
        !report.contains("private-invoice")
            && !report.contains(&*fixture.directory.to_string_lossy())
    );
    assert!(
        report.contains("relative dates") && report.contains("pixels per point"),
        "{report}"
    );
    workspace.dispatch_command(copy, &context);
    assert!(workspace.status.contains("copied"));
    assert!(
        workspace.status_bar_visible(),
        "No visible copy confirmation"
    );
    workspace.native_toolbar_attached = true;
    workspace.native_archive_path_bounds = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(480.0, 27.0),
    ));
    assert_eq!(workspace.native_copy_notice(), Some("Diagnostics copied"));
    assert!(!workspace.status_bar_visible());
    workspace.status = "Ready".into();
    assert_eq!(workspace.native_copy_notice(), None);
    assert_eq!(*desktop.copies.lock().unwrap(), [report]);
    assert_eq!(workspace.selected, Some(selection));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_diagnostics_include_the_live_preview_and_finder_switches() {
    let mut workspace = ArchiveWorkspace::default();
    workspace.use_system_viewer.choose(false);
    workspace.stored.set_opens_archives_as_folders(true);
    let report = workspace.diagnostics(&egui::Context::default());
    assert!(
        report.contains("built-in viewer") && report.contains("archives as folders in Finder"),
        "{report}"
    );
}

#[test]
fn the_settings_file_is_shown_or_its_folder_until_a_setting_is_saved() {
    let fixture = Fixture::new(b"unused.txt");
    let settings = fixture.directory.join("ArcForge").join("settings.json");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    assert!(
        !workspace.help_item_enabled(HelpItem::RevealSettings),
        "without a file manager"
    );
    workspace.load_settings(settings.clone(), &context);
    assert!(!workspace.help_item_enabled(HelpItem::RevealSettings));
    let desktop = Arc::new(FakeDesktop::default());
    workspace.set_desktop(desktop.clone());
    assert!(workspace.toolbar_state().can_reveal_settings);

    // Nothing saved and no folder yet: there is nothing to show.
    workspace.dispatch_command(WorkspaceCommand::Help(HelpItem::RevealSettings), &context);
    assert!(
        workspace.status.contains("no settings yet"),
        "{}",
        workspace.status
    );
    // The folder exists: it is shown.
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    workspace.dispatch_command(WorkspaceCommand::Help(HelpItem::RevealSettings), &context);
    // A saved file is shown itself.
    fs::write(&settings, "{}").unwrap();
    workspace.dispatch_command(WorkspaceCommand::Help(HelpItem::RevealSettings), &context);
    // Each is shown from a thread of its own, in either order.
    let mut revealed = wait_for_reveal(&desktop, 2);
    revealed.sort();
    assert_eq!(revealed, [settings.parent().unwrap().to_owned(), settings]);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_unreadable_settings_offer_finder_without_enabling_activity_persistence() {
    use crate::{FormHost, FormWindow};
    use arcforge_core::activity::ActivityRetention;
    use arcforge_form::{Control, FormEvent};

    let fixture = Fixture::new(b"unused.txt");
    let settings = fixture.directory.join("settings.json");
    fs::write(&settings, "{").unwrap();
    let desktop = Arc::new(FakeDesktop::default());
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_desktop(desktop.clone());
    workspace.set_form_host(FormHost::Modeless);
    workspace.load_settings(settings.clone(), &context);
    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    let form = workspace.form(FormWindow::Settings, &context).unwrap();
    let show = form.pages[0]
        .rows
        .iter()
        .find(|row| {
            matches!(&row.control,
        Control::Button { title } if title == "Show Settings File in Finder")
        })
        .unwrap();
    assert!(show.enabled && show.detail.contains("until you quit"));
    workspace.apply_form_event(
        FormWindow::Settings,
        FormEvent::Press { row: show.key },
        &context,
    );
    assert_eq!(
        wait_for_reveal(&desktop, 1),
        std::slice::from_ref(&settings)
    );
    let rows = &form.pages.last().unwrap().rows;
    assert!(
        !rows
            .iter()
            .find(|row| row.label == "Settings")
            .unwrap()
            .enabled
    );
    let log = rows
        .iter()
        .find(|row| row.label == "Keep the activity log")
        .unwrap();
    assert!(!log.enabled);
    workspace.apply_form_event(
        FormWindow::Settings,
        FormEvent::Choose {
            row: log.key,
            option: 2,
        },
        &context,
    );
    assert_eq!(workspace.activity.retention(), ActivityRetention::Session);
    drop(workspace);
    assert_eq!(fs::read(&settings).unwrap(), b"{");
}

#[test]
fn every_help_item_has_a_title_and_the_menu_separates_its_groups() {
    let titles: Vec<&str> = HelpItem::MENU
        .iter()
        .map(|(item, _)| item.title())
        .collect();
    assert_eq!(titles.len(), 9);
    assert!(titles.iter().all(|title| !title.is_empty()));
    assert!(titles[4].ends_with('…'), "Report an Issue asks for more");
    let separated: Vec<bool> = HelpItem::MENU
        .iter()
        .map(|(_, separated)| *separated)
        .collect();
    assert_eq!(
        separated,
        [false, true, false, false, true, false, false, true, true]
    );
}

/// A shell attach that fails, as `apps/arcforge` reports one on macOS (#664):
/// one alert names the reason, the drawn menu bar keeps the commands
/// reachable below the native title bar, Copy Diagnostics records the
/// reason, and Quit closes the window through the ordinary close path.
#[test]
fn a_failed_native_shell_attach_is_reported_once_and_keeps_drawn_menus() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let reason = "the AppKit window containing the desktop view was not found";
    let size = egui::vec2(1100.0, 700.0);
    let shown = |answer: NativeAlertAnswer| {
        let context = egui::Context::default();
        let alerts = Rc::new(RefCell::new(Vec::<NativeAlert>::new()));
        let mut workspace = ArchiveWorkspace::default();
        workspace.set_native_alerts(Box::new({
            let alerts = alerts.clone();
            move |alert, _| {
                alerts.borrow_mut().push(alert);
                Box::pin(std::future::ready(answer.clone()))
            }
        }));
        (context, workspace, alerts)
    };

    let (context, mut workspace, alerts) = shown(NativeAlertAnswer::Cancel);
    let before = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    assert_eq!(
        painted_text_rect(&before, "File").is_some(),
        !cfg!(target_os = "macos"),
        "only macOS takes its menu bar from the shell",
    );
    assert!(!workspace.diagnostics(&context).contains("Native shell"));

    // The title bar of a full-size content view covers this much content.
    let title_bar = 28.0;
    workspace.report_native_shell_failure(reason, title_bar);
    for _ in 0..3 {
        workspace.service_native_picker(&NoNativeParent, &context);
    }
    {
        let alerts = alerts.borrow();
        assert_eq!(alerts.len(), 1, "the failure is reported once");
        let alert = &alerts[0];
        assert_eq!(alert.kind, AlertKind::Warning);
        assert_eq!(alert.dismiss, Dismiss::Ok);
        assert_eq!(alert.actions.len(), 1);
        assert_eq!(alert.actions[0].label, "Quit ArcForge");
        assert!(
            alert
                .details
                .as_deref()
                .is_some_and(|details| details.contains(reason)),
            "the alert names the reason: {:?}",
            alert.details
        );
    }
    let clear_panes = |context: &egui::Context| {
        let mut colors = None;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            colors = Some([crate::sidebar_color(ui), crate::inspector_color(ui)]);
        });
        output.textures_delta.clear();
        colors.unwrap() == [egui::Color32::TRANSPARENT; 2]
    };
    assert_eq!(
        clear_panes(&context),
        cfg!(target_os = "macos"),
        "macOS side panes show the shell's AppKit material"
    );
    // Where the menu bar was already drawn (Windows and Linux), its new top
    // margin takes egui one frame to lay out, and that frame paints no
    // headings. Judge the frame after it.
    native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let after = native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    assert!(
        !clear_panes(&context),
        "without the shell no material lies behind the side panes"
    );
    let (file, _) = painted_text_rect(&after, "File")
        .expect("the drawn menu bar replaces the missing AppKit menus");
    assert!(
        file.min.y >= title_bar,
        "the menu bar starts below the title bar: {file:?}"
    );
    assert!(
        !after.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::Close),
        "OK keeps the window open"
    );
    let report = workspace.diagnostics(&context);
    assert!(
        report.contains(&format!("Native shell: unavailable ({reason})")),
        "{report}"
    );

    let (context, mut workspace, alerts) = shown(NativeAlertAnswer::Action(0));
    workspace.report_native_shell_failure(reason, 0.0);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(alerts.borrow().len(), 1);
    let output = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    assert!(
        output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::Close),
        "Quit ArcForge closes the window"
    );
}
