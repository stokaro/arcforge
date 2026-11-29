//! Which panes are shown and the list view survive a restart, whichever
//! command or button changed them.

use std::time::{Duration, Instant};

use super::*;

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

#[test]
fn the_list_view_chosen_last_opens_the_next_archive() {
    let folder = Folder::new();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(folder.settings(), &context);
    assert_eq!(workspace.view_mode, ViewMode::Outline);
    workspace.dispatch_command(WorkspaceCommand::ViewFlat, &context);
    assert_eq!(workspace.view_mode, ViewMode::Flat);
    wait_for_settings(&folder.settings(), |settings| {
        settings.list_view() == arcforge_core::settings::ListView::List
    });

    let mut again = restarted(&folder);
    assert_eq!(again.view_mode, ViewMode::Flat);
    // Opening or reverting a document starts in it rather than in Outline.
    again.view_mode = ViewMode::Outline;
    again.reset_document_view();
    assert_eq!(again.view_mode, ViewMode::Flat);
    assert_eq!(again.applied_view_mode, ViewMode::Flat);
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
