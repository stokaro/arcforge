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
}

impl Desktop for FakeDesktop {
    fn reveal(&self, path: &Path) -> Result<(), String> {
        self.revealed.lock().unwrap().push(path.to_owned());
        Ok(())
    }

    fn system(&self) -> String {
        "TestOS 1.2".into()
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
        report.contains("Settings changed from the defaults: appearance dark"),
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

#[test]
fn every_help_item_has_a_title_and_the_menu_separates_its_groups() {
    let titles: Vec<&str> = HelpItem::MENU
        .iter()
        .map(|(item, _)| item.title())
        .collect();
    assert_eq!(titles.len(), 6);
    assert!(titles.iter().all(|title| !title.is_empty()));
    assert!(titles[3].ends_with('…'), "Report an Issue asks for more");
    let separated: Vec<bool> = HelpItem::MENU
        .iter()
        .map(|(_, separated)| *separated)
        .collect();
    assert_eq!(separated, [false, true, false, true, false, true]);
}
