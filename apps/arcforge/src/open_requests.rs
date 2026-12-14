//! Files the operating system asks the running desktop to open.
//!
//! macOS delivers them as open-documents Apple events, at launch and while
//! the application runs. Second launches on Windows and Linux forward their
//! command-line paths to the existing process. The native document registry
//! sends each request to its owning archive workspace.

use std::path::PathBuf;

use arcforge_ui_egui::ArchiveWorkspace;
use eframe::egui;

#[cfg(target_os = "linux")]
pub(crate) use arcforge_platform_linux::desktop_open::Intent;
#[cfg(target_os = "macos")]
pub(crate) use arcforge_platform_macos::OpenIntent as Intent;
#[cfg(windows)]
pub(crate) use arcforge_platform_windows::desktop_open::Intent;

/// One request from the system.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct SystemRequest {
    /// The files, as native paths.
    pub(crate) paths: Vec<PathBuf>,
    /// How many of its files the system could not find.
    pub(crate) unresolved: usize,
    /// The sender brought ArcForge to the front.
    pub(crate) activated: bool,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub(crate) intent: Intent,
    /// A launcher-provided token still to be used on the chosen Linux window.
    #[cfg(target_os = "linux")]
    pub(crate) startup_token: Option<String>,
}
/// A source of open requests, oldest first.
pub(crate) trait OpenRequestSource {
    fn take(&mut self) -> Vec<SystemRequest>;
}

#[derive(Default)]
pub(crate) struct OpenRequestRouter {
    source: Option<Box<dyn OpenRequestSource>>,
}

impl OpenRequestRouter {
    pub(crate) fn new(source: Option<Box<dyn OpenRequestSource>>) -> Self {
        Self { source }
    }

    pub(crate) fn take(&mut self) -> Vec<SystemRequest> {
        self.source
            .as_mut()
            .map_or_else(Vec::new, |source| source.take())
    }

    /// Hand the newest files to the workspace. The window holds one
    /// archive, so an older request of the same frame would only be
    /// replaced; the files none of them found are added up.
    ///
    /// The sender decides whether ArcForge comes forward: Launch Services
    /// has already activated it for Finder, the Dock and `open -a`, and
    /// leaves it alone for a background open. Activation does not bring a
    /// minimized window out of the Dock, so the router does that, and only
    /// for a request that activated ArcForge.
    pub(crate) fn route(&mut self, workspace: &mut ArchiveWorkspace, context: &egui::Context) {
        let requests = self.take();
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        let requests: Vec<_> = requests
            .into_iter()
            .filter(|request| request.intent == Intent::OpenArchives)
            .collect();
        let unresolved = requests.iter().map(|request| request.unresolved).sum();
        let activated = requests.iter().any(|request| request.activated);
        let paths = requests
            .into_iter()
            .rev()
            .map(|request| request.paths)
            .find(|paths| !paths.is_empty())
            .unwrap_or_default();
        if paths.is_empty() && unresolved == 0 {
            return;
        }
        workspace.open_files_from_system(paths, unresolved, context);
        if activated && context.input(|input| input.viewport().minimized == Some(true)) {
            context.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use super::*;

    /// Requests a test queues, delivered on the next frame.
    #[derive(Clone, Default)]
    struct FakeSource(Rc<RefCell<VecDeque<SystemRequest>>>);

    impl FakeSource {
        /// A request from Finder or `open -a`, which activates ArcForge.
        fn send(&self, paths: &[&std::path::Path]) {
            self.send_request(paths, 0, true);
        }

        fn send_request(&self, paths: &[&std::path::Path], unresolved: usize, activated: bool) {
            self.0.borrow_mut().push_back(SystemRequest {
                paths: paths.iter().map(|path| path.to_path_buf()).collect(),
                unresolved,
                activated,
                #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
                intent: Intent::OpenArchives,
                #[cfg(target_os = "linux")]
                startup_token: None,
            });
        }
    }

    impl OpenRequestSource for FakeSource {
        fn take(&mut self) -> Vec<SystemRequest> {
            self.0.borrow_mut().drain(..).collect()
        }
    }

    /// The classic ZIP fixture the CLI and package checks also read.
    fn write_fixture(path: &std::path::Path) {
        let hex: String = include_str!("../../../tests/fixtures/python-zipfile.hex")
            .split_whitespace()
            .collect();
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
            .collect();
        std::fs::write(path, bytes).unwrap();
    }

    /// An isolated directory, removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "arcforge-open-requests-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn archive(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            write_fixture(&path);
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct Desktop {
        router: OpenRequestRouter,
        workspace: ArchiveWorkspace,
        context: egui::Context,
    }

    impl Desktop {
        fn new(source: &FakeSource) -> Self {
            Self {
                router: OpenRequestRouter::new(Some(Box::new(source.clone()))),
                workspace: ArchiveWorkspace::default(),
                context: egui::Context::default(),
            }
        }

        /// One frame as eframe runs `DesktopApp`, returning the commands
        /// that raise the window (egui sends others, such as its theme). A
        /// minimized window gets only the logic pass, without `ui`.
        fn frame(&mut self, minimized: bool) -> Vec<egui::ViewportCommand> {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1050.0, 680.0),
                )),
                ..Default::default()
            };
            input
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .minimized = Some(minimized);
            let mut commands = if minimized {
                let mut output = self.context.run_logic(&input, |context| {
                    self.router.route(&mut self.workspace, context);
                });
                output
                    .viewport_commands
                    .remove(&egui::ViewportId::ROOT)
                    .unwrap_or_default()
            } else {
                let mut output = self.context.run_ui(input, |ui| {
                    self.router.route(&mut self.workspace, ui.ctx());
                    self.workspace.show(ui);
                });
                output.textures_delta.clear();
                output
                    .viewport_output
                    .remove(&egui::ViewportId::ROOT)
                    .map(|viewport| viewport.commands)
                    .unwrap_or_default()
            };
            commands.retain(|command| {
                matches!(
                    command,
                    egui::ViewportCommand::Focus | egui::ViewportCommand::Minimized(_)
                )
            });
            commands
        }

        /// Draw frames until the workspace shows `name`, as the worker
        /// finishes reading it.
        fn wait_for_title(&mut self, name: &str) {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !self.workspace.portable_window_title().starts_with(name) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "{name} did not open; the title is {}",
                    self.workspace.portable_window_title()
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
                self.frame(false);
            }
        }
    }

    #[test]
    fn a_request_to_a_minimized_window_opens_its_archive_and_restores_the_window() {
        let scratch = Scratch::new();
        let archive = scratch.archive("-Zwölf Ärger 日本 archive.zip");
        let source = FakeSource::default();
        let mut desktop = Desktop::new(&source);
        assert!(desktop.frame(false).is_empty());

        // Only the logic pass runs while the window is in the Dock.
        source.send(&[&archive]);
        assert_eq!(
            desktop.frame(true),
            [egui::ViewportCommand::Minimized(false)]
        );
        desktop.wait_for_title("-Zwölf Ärger 日本 archive.zip");
    }

    #[test]
    fn a_background_request_opens_its_archive_and_leaves_the_window_where_it_is() {
        let scratch = Scratch::new();
        let archive = scratch.archive("background.zip");
        let source = FakeSource::default();
        let mut desktop = Desktop::new(&source);
        desktop.frame(false);

        // `open -g`: ArcForge stays in the background, and in the Dock.
        source.send_request(&[&archive], 0, false);
        assert!(desktop.frame(true).is_empty());
        desktop.wait_for_title("background.zip");
    }

    #[test]
    fn a_visible_window_is_left_to_the_activation_launch_services_did() {
        let scratch = Scratch::new();
        let archive = scratch.archive("visible.zip");
        let source = FakeSource::default();
        let mut desktop = Desktop::new(&source);
        desktop.frame(false);

        // No Focus: it would activate ArcForge even for a background open.
        source.send(&[&archive]);
        assert!(desktop.frame(false).is_empty());
        desktop.wait_for_title("visible.zip");
    }

    #[test]
    fn the_newest_request_of_a_frame_wins_and_empty_ones_are_ignored() {
        let scratch = Scratch::new();
        let older = scratch.archive("older.zip");
        let newer = scratch.archive("with space newer.zip");
        let source = FakeSource::default();
        let mut desktop = Desktop::new(&source);

        source.send(&[&older]);
        source.send(&[&newer]);
        source.send(&[]);
        desktop.frame(false);
        desktop.wait_for_title("with space newer.zip");

        // A later request replaces the open archive, as Open… would.
        source.send(&[&older]);
        desktop.frame(false);
        desktop.wait_for_title("older.zip");
    }

    #[test]
    fn a_request_whose_files_were_all_not_found_still_restores_the_window() {
        let source = FakeSource::default();
        let mut desktop = Desktop::new(&source);
        desktop.frame(false);
        // The message line says so, so the window comes out of the Dock.
        source.send_request(&[], 1, true);
        assert_eq!(
            desktop.frame(true),
            [egui::ViewportCommand::Minimized(false)]
        );
    }

    #[test]
    fn without_a_source_nothing_is_routed() {
        let mut router = OpenRequestRouter::new(None);
        let mut workspace = ArchiveWorkspace::default();
        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            router.route(&mut workspace, ui.ctx());
        });
        output.textures_delta.clear();
        let commands = output
            .viewport_output
            .remove(&egui::ViewportId::ROOT)
            .map(|viewport| viewport.commands)
            .unwrap_or_default();
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                egui::ViewportCommand::Focus | egui::ViewportCommand::Minimized(_)
            )),
            "{commands:?}"
        );
    }
}
