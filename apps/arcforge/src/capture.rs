//! Developer-only capture of a real native eframe window.
//!
//! The public screenshot callback reads the window's rendered client framebuffer.
//! It does not include OS decorations. `xtask gui-capture` owns the fixture,
//! process deadline, source provenance and external native dialog capture.

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use arcforge_ui_egui::native_capture::{FilenameInteraction, InspectorLayout, ReadyScene, Scene};
use eframe::egui;
use image::ImageEncoder;
use serde_json::{Value, json};

use super::platform::NativeShell;

#[cfg(target_os = "macos")]
mod outline_scroll;
#[cfg(target_os = "macos")]
mod pane_motion;

#[path = "../../../tests/support/native_capture_time.rs"]
mod capture_time;

const SESSION_DEADLINE: Duration = capture_time::session(Scene::ALL.len());
const SCENE_DEADLINE: Duration = Duration::from_secs(60);
#[cfg(target_os = "macos")]
const OUTLINE_DEADLINE: Duration = Duration::from_secs(180);
const ACK_DEADLINE: Duration = Duration::from_secs(45);
const MAX_PIXELS: usize = 16 * 1024 * 1024;

fn capture_timeout(elapsed: Duration, scene_elapsed: Duration) -> Option<(&'static str, Duration)> {
    if elapsed >= SESSION_DEADLINE {
        Some(("session", SESSION_DEADLINE))
    } else if scene_elapsed >= SCENE_DEADLINE {
        Some(("scene", SCENE_DEADLINE))
    } else {
        None
    }
}

type Outcome = Arc<Mutex<Option<Result<(), String>>>>;

/// The fixture `xtask gui-capture` writes beside the scene folder, which
/// scene 01 opens.
const DEMO_ARCHIVE: &str = "workspace-demo.zip";

// Scene 79 needs 392 points for the 14 Files rows from the XZ stream
// through the locked RAR. The short Windows fixture otherwise has 376.
#[cfg(windows)]
const FILES_EXTRA_HEIGHT: f32 = 40.0;

/// Only the separate macOS outline scroll launch opens its archive when
/// the window starts; the scene sequence starts with nothing open.
fn opens_archive_at_start() -> bool {
    #[cfg(target_os = "macos")]
    return outline_scroll::requested();
    #[cfg(not(target_os = "macos"))]
    return false;
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Options {
    pub directory: PathBuf,
    pub archive: PathBuf,
}

fn capture_options() -> eframe::NativeOptions {
    let options = super::platform::native_options(None);
    #[cfg(windows)]
    let options = eframe::NativeOptions {
        // The hosted Windows desktop is smaller than the default workspace.
        // Keep the entire frame on screen, including the native caption.
        viewport: options
            .viewport
            .with_inner_size([960.0, 640.0])
            .with_position([24.0, 24.0]),
        ..options
    };
    options
}

pub(crate) fn run(options: Options) -> ExitCode {
    let outcome = Outcome::default();
    let app_outcome = outcome.clone();
    if let Err(error) = fs::create_dir(&options.directory) {
        eprintln!("arcforge capture: create a new output directory: {error}");
        return ExitCode::FAILURE;
    }
    arcforge_ui_egui::typography::prepare();
    let result = eframe::run_native(
        "ArcForge",
        capture_options(),
        Box::new(move |context| {
            #[cfg(target_os = "macos")]
            if !context.wgpu_render_state.as_ref().is_some_and(|state| {
                state.adapter.get_info().backend == eframe::wgpu::Backend::Metal
            }) {
                return Err("the native macOS capture did not start a Metal renderer".into());
            }
            let preferences = options
                .directory
                .join("filename-preferences")
                .join("filename-decisions.json");
            // The observer has captured a native menu once it acknowledges
            // the scene that opened it; the menu then closes as dismissed.
            // The check is bound to that scene, so an acknowledgement left
            // from an earlier scene does not close a later menu. It also
            // closes the menu once the session moves on or finishes, so a
            // failed run is not held open by AppKit's menu tracking.
            let current_scene = std::rc::Rc::new(std::cell::Cell::new(0));
            let mut native_shell = crate::platform::NativeShell::default();
            native_shell.set_context_menu_dismiss({
                let current_scene = std::rc::Rc::clone(&current_scene);
                let directory = options.directory.clone();
                std::rc::Rc::new(move || -> Box<dyn Fn() -> bool> {
                    let opened = current_scene.get();
                    let acknowledged = Scene::ALL
                        .get(opened)
                        .map(|scene| directory.join(format!("{}.continue", scene.name())));
                    let current_scene = std::rc::Rc::clone(&current_scene);
                    Box::new(move || {
                        current_scene.get() != opened
                            || acknowledged
                                .as_ref()
                                .is_some_and(|path| path.try_exists().unwrap_or(false))
                    })
                })
            });
            #[cfg(windows)]
            native_shell.set_open_with_inspector({
                let current_scene = std::rc::Rc::clone(&current_scene);
                let path = options.directory.join(format!("{}-bitmaps.json", Scene::EntryMenu.name()));
                move |evidence| {
                    if !matches!(Scene::ALL.get(current_scene.get()), Some(Scene::EntryMenu)) {
                        return;
                    }
                    let path = path.clone();
                    std::thread::spawn(move || {
                        let report = json!({
                            "process_id": std::process::id(),
                            "menu_handle": evidence.menu_handle,
                            "parent_menu_handle": evidence.parent_menu_handle,
                            "application_dpi": evidence.application_dpi,
                            "bitmaps": evidence.bitmaps,
                        });
                        let temporary = path.with_extension("tmp");
                        if let Err(error) = fs::write(&temporary, report.to_string())
                            .and_then(|()| fs::rename(&temporary, &path))
                        {
                            eprintln!("arcforge capture: could not record the native menu bitmaps: {error}");
                        }
                    });
                }
            });
            // Scene 00 records the window before anything is opened, and
            // scene 01 opens the archive from it. The separate outline
            // scroll launch starts with its long archive open.
            let startup_archive = if opens_archive_at_start() {
                Some(options.archive)
            } else if options
                .directory
                .parent()
                .map(|folder| folder.join(DEMO_ARCHIVE))
                == Some(options.archive)
            {
                None
            } else {
                return Err(
                    format!("the capture opens {DEMO_ARCHIVE} beside its scene folder").into(),
                );
            };
            let capture = Session::new(
                options.directory,
                context.egui_ctx.clone(),
                app_outcome,
                current_scene,
            )?;
            let mut workspace = super::desktop_workspace(startup_archive);
            crate::platform::install_clipboard(&context.egui_ctx, false);
            crate::platform::install_alerts(&mut workspace);
            // A store in memory with the platform's wording: the scenes show
            // the choice to remember and never touch the runner's keychain.
            {
                use arcforge_core::archive::credentials::{
                    MemoryStore, RememberedPasswords, StoreKind,
                };
                if let Some(kind) = StoreKind::of_this_system() {
                    workspace.set_credential_store(RememberedPasswords::new(std::sync::Arc::new(
                        MemoryStore::new(kind),
                    )));
                }
            }
            crate::platform::install_file_icons(&mut workspace, &context.egui_ctx);
            workspace.capture_filename_preferences(preferences);
            // Light whatever the runner's system uses; the dark scenes
            // switch as View > Appearance does, without saving.
            workspace.show_appearance(arcforge_ui_egui::Appearance::Light, &context.egui_ctx);
            Ok(Box::new(super::DesktopApp {
                workspace,
                native_shell,
                #[cfg(any(windows, target_os = "macos"))]
                form_windows: Default::default(),
                // A capture has no settings file, so nothing is saved.
                window_size: Default::default(),
                #[cfg(all(windows, feature = "winui"))]
                winui_strip: Default::default(),
                #[cfg(any(target_os = "linux", target_os = "freebsd"))]
                wayland_drops: Default::default(),
                capture: Some(capture),
                type_capture: None,
                alert_replay: None,
                // Scenes are scripted: files the system sends are not
                // listened for.
                open_requests: Default::default(),
            }))
        }),
    );
    if let Err(error) = result {
        eprintln!("arcforge capture: could not run the native window: {error}");
        return ExitCode::FAILURE;
    }
    match outcome.lock().ok().and_then(|mut result| result.take()) {
        Some(Ok(())) => ExitCode::SUCCESS,
        Some(Err(error)) => {
            eprintln!("arcforge capture: {error}");
            ExitCode::FAILURE
        }
        None => {
            eprintln!("arcforge capture: window closed before all scenes completed");
            ExitCode::FAILURE
        }
    }
}

enum Event {
    Painted,
    Saved,
    Failed(String),
}

struct Shot {
    scene: Scene,
    image: Option<Arc<egui::ColorImage>>,
    metadata: Value,
}

/// How the capture answers an AppKit alert sheet after its scene.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AlertAnswer {
    /// End the sheet as if its button at this index, 0 for the first, was
    /// clicked.
    Button(isize),
    /// Press Return to activate the sheet's verified default action.
    Return,
    /// Press Escape in the sheet, which has to choose Cancel.
    Escape,
}

impl std::fmt::Display for AlertAnswer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Button(index) => write!(formatter, "button {index}"),
            Self::Return => formatter.write_str("return"),
            Self::Escape => formatter.write_str("escape"),
        }
    }
}

enum Phase {
    Preparing,
    AwaitingPaint(ReadyScene),
    Painted(ReadyScene),
    Saving,
    /// Every scene is saved; the last scene's alert closes and the
    /// workspace undoes what the capture did for it before the run ends.
    Closing,
    Finished,
}

#[cfg(target_os = "macos")]
#[derive(Default)]
enum ExtractionReplay {
    #[default]
    Continue,
    Confirm {
        options_window: u32,
    },
    Confirmed {
        options_window: u32,
        alert_window: u32,
    },
}

pub(crate) struct Session {
    started: Instant,
    scene_started: Instant,
    scene_index: usize,
    /// The scene index shared with the native shell's menu dismiss check.
    current_scene: std::rc::Rc<std::cell::Cell<usize>>,
    phase: Phase,
    events: Receiver<Event>,
    event_sender: SyncSender<Event>,
    writer: SyncSender<Shot>,
    outcome: Outcome,
    panel_window_id: Option<u32>,
    panel_to_cancel: Option<u32>,
    alert_window_id: Option<u32>,
    alert_to_cancel: Option<u32>,
    /// How the captured alert sheet is answered: by default its second
    /// button, Cancel on macOS (Save, Cancel, Don't Save).
    alert_answer: AlertAnswer,
    #[cfg(target_os = "macos")]
    save_review_focus_requested: bool,
    /// Scene 30 asks for focus once: the panels of the earlier scenes leave
    /// the app inactive on hosted macOS.
    #[cfg(target_os = "macos")]
    source_changed_focus_requested: bool,
    #[cfg(target_os = "macos")]
    extraction_replay: ExtractionReplay,
    saved_copy: PathBuf,
    entry_menu_click_sent: bool,
    background_menu_click_sent: bool,
    dark_menu_click_sent: bool,
    /// Scene 40: the file it right-clicks once the first file is selected,
    /// and whether the click was sent.
    unselected_menu_row: Option<(String, bool)>,
    /// The system's number of the Settings window, while it is open.
    #[cfg(any(target_os = "macos", windows))]
    form_window_id: Option<u64>,
    /// Scenes 13 and 152 have typed their new name.
    rename_input_sent: bool,
    direct_rename_input_sent: bool,
    /// Scenes 153 and 154 were given the platform's file clipboard.
    collect_clipboard_installed: bool,
    /// Where the move drag is held; the button is released there after the
    /// drag scene is saved.
    move_drop_position: Option<egui::Pos2>,
    filename_selection_sent: bool,
    pending_input: VecDeque<egui::Event>,
    native_history_shortcut: Option<bool>,
    #[cfg(target_os = "macos")]
    history_focus_requested: bool,
    #[cfg(target_os = "macos")]
    native_filename_action: Option<arcforge_ui_egui::FilenameReviewAction>,
    wide_workspace_size: Option<egui::Vec2>,
    restore_wide_workspace: bool,
    #[cfg(target_os = "macos")]
    pane_motion: pane_motion::Probe,
    #[cfg(target_os = "macos")]
    outline_scroll: Option<outline_scroll::Probe>,
}

impl Session {
    fn new(
        directory: PathBuf,
        context: egui::Context,
        outcome: Outcome,
        current_scene: std::rc::Rc<std::cell::Cell<usize>>,
    ) -> std::io::Result<Self> {
        // Keep the runner's initial pointer off the rows and their tooltips.
        context.send_viewport_cmd(egui::ViewportCommand::CursorPosition(egui::pos2(2.0, 2.0)));
        #[cfg(any(target_os = "macos", windows))]
        context.send_viewport_cmd(egui::ViewportCommand::Focus);
        let saved_copy = directory
            .parent()
            .ok_or_else(|| std::io::Error::other("capture directory requires a parent"))?
            .join("workspace-demo-edited.zip");
        #[cfg(target_os = "macos")]
        let outline_scroll = outline_scroll::Probe::from_environment(directory.clone());
        let (writer, shots) = mpsc::sync_channel::<Shot>(1);
        let (event_sender, events) = mpsc::sync_channel(4);
        let sender = event_sender.clone();
        let thread = std::thread::Builder::new()
            .name("arcforge-capture-writer".into())
            .spawn(move || {
                while let Ok(shot) = shots.recv() {
                    let event = match save_shot(&directory, shot) {
                        Ok(()) => Event::Saved,
                        Err(error) => Event::Failed(error),
                    };
                    if sender.send(event).is_err() {
                        break;
                    }
                    context.request_repaint();
                }
            })?;
        // The writer has bounded work and exits when the session closes its channel.
        drop(thread);
        let started = Instant::now();
        Ok(Self {
            started,
            scene_started: started,
            scene_index: 0,
            current_scene,
            phase: Phase::Preparing,
            events,
            event_sender,
            writer,
            outcome,
            panel_window_id: None,
            panel_to_cancel: None,
            alert_window_id: None,
            alert_to_cancel: None,
            alert_answer: AlertAnswer::Button(1),
            #[cfg(target_os = "macos")]
            save_review_focus_requested: false,
            #[cfg(target_os = "macos")]
            source_changed_focus_requested: false,
            #[cfg(target_os = "macos")]
            extraction_replay: ExtractionReplay::default(),
            saved_copy,
            entry_menu_click_sent: false,
            background_menu_click_sent: false,
            dark_menu_click_sent: false,
            unselected_menu_row: None,
            #[cfg(any(target_os = "macos", windows))]
            form_window_id: None,
            rename_input_sent: false,
            direct_rename_input_sent: false,
            collect_clipboard_installed: false,
            move_drop_position: None,
            filename_selection_sent: false,
            pending_input: VecDeque::new(),
            native_history_shortcut: None,
            #[cfg(target_os = "macos")]
            history_focus_requested: false,
            #[cfg(target_os = "macos")]
            native_filename_action: None,
            wide_workspace_size: None,
            restore_wide_workspace: false,
            #[cfg(target_os = "macos")]
            pane_motion: pane_motion::Probe::default(),
            #[cfg(target_os = "macos")]
            outline_scroll,
        })
    }

    pub(crate) fn before_native_picker(
        &mut self,
        workspace: &mut arcforge_ui_egui::ArchiveWorkspace,
        context: &egui::Context,
    ) {
        if matches!(self.phase, Phase::Preparing)
            && Scene::ALL.get(self.scene_index) == Some(&Scene::ListingExported)
            && let Err(error) = workspace
                .capture_listing_destination(&self.saved_copy.with_extension("csv"), context)
        {
            self.finish(Err(error), context);
        }
    }

    fn resize_for_workspace_capture(
        &mut self,
        finished: Scene,
        context: &egui::Context,
        shell: &NativeShell,
    ) -> Result<(), String> {
        let size = match finished {
            Scene::FilteredWorkspace => {
                let wide = context
                    .input(|input| input.viewport().inner_rect.map(|rect| rect.size()))
                    .ok_or("the wide workspace capture has no window size")?;
                self.wide_workspace_size = Some(wide);
                egui::vec2(crate::window_size::MIN_INNER_SIZE[0], wide.y)
            }
            #[cfg(windows)]
            Scene::RarSavedCopy | Scene::FilesSidebarArchives => {
                let wide = self.wide_workspace_size.ok_or("missing workspace size")?;
                if finished == Scene::RarSavedCopy {
                    egui::vec2(wide.x, wide.y + FILES_EXTRA_HEIGHT)
                } else {
                    wide
                }
            }
            Scene::CompactToolbar => {
                context.set_zoom_factor(2.0);
                return Ok(());
            }
            Scene::ZoomedWorkspace => {
                context.set_zoom_factor(1.0);
                self.restore_wide_workspace = true;
                return Ok(());
            }
            _ => return Ok(()),
        };
        shell.request_inner_size(context, size);
        Ok(())
    }

    fn workspace_capture_size_is_ready(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        shell: &NativeShell,
    ) -> bool {
        #[cfg(target_os = "macos")]
        if scene == Scene::SourceChanged
            && !self.source_changed_focus_requested
            && context.input(|input| input.viewport().focused != Some(true))
        {
            // The matched source conflict frame shows the active window, as
            // the user sees it after switching back from the other app.
            self.source_changed_focus_requested = true;
            context.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if cfg!(target_os = "macos")
            && matches!(
                scene,
                Scene::FreshStart
                    | Scene::Text
                    | Scene::FilteredWorkspace
                    | Scene::SourceChanged
                    | Scene::CompactToolbar
                    | Scene::ZoomedWorkspace
                    | Scene::RestoredWorkspace
            )
            && !context.input(|input| input.viewport().focused == Some(true))
        {
            return false;
        }
        let zoom = context.zoom_factor();
        let expected_zoom = if scene == Scene::ZoomedWorkspace {
            2.0
        } else {
            1.0
        };
        if matches!(
            scene,
            Scene::CompactToolbar
                | Scene::ZoomedWorkspace
                | Scene::RestoredWorkspace
                | Scene::EntryMenu
        ) && zoom != expected_zoom
        {
            return false;
        }
        if scene == Scene::RestoredWorkspace && self.restore_wide_workspace {
            // The resize command uses egui's current zoom. Restore 1x before
            // sending the original logical width back to the windowing layer.
            if let Some(size) = self.wide_workspace_size {
                shell.request_inner_size(context, size);
            }
            self.restore_wide_workspace = false;
        }
        let Some(wide) = self.wide_workspace_size else {
            return true;
        };
        let expected = match scene {
            Scene::CompactToolbar | Scene::ZoomedWorkspace => {
                egui::vec2(crate::window_size::MIN_INNER_SIZE[0], wide.y)
            }
            Scene::RestoredWorkspace | Scene::EntryMenu => wide,
            #[cfg(windows)]
            Scene::FilesSidebarArchives => egui::vec2(wide.x, wide.y + FILES_EXTRA_HEIGHT),
            #[cfg(windows)]
            Scene::ArchiveSearchStatus => wide,
            _ => return true,
        };
        context.input(|input| {
            input.viewport().inner_rect.is_some_and(|rect| {
                (rect.width() * zoom - expected.x).abs() < 1.0
                    && (rect.height() * zoom - expected.y).abs() < 1.0
            })
        })
    }

    /// Whether the scene is about the last lines of the report in Activity.
    #[cfg(any(target_os = "macos", windows))]
    pub(crate) fn shows_report_end(&self) -> bool {
        Scene::ALL.get(self.scene_index) == Some(&Scene::ExtractNewNames)
    }

    /// Which system window shows New Archive, Settings or Activity in this
    /// frame. No scene has two of them.
    #[cfg(any(target_os = "macos", windows))]
    pub(crate) fn observe_form(
        &mut self,
        window_id: impl Fn(arcforge_ui_egui::FormWindow) -> Option<u64>,
    ) {
        use arcforge_ui_egui::FormWindow;
        self.form_window_id = [
            FormWindow::NewArchive,
            FormWindow::Settings,
            FormWindow::Activity,
        ]
        .into_iter()
        .find_map(window_id);
    }

    pub(crate) fn after_frame(
        &mut self,
        workspace: &mut arcforge_ui_egui::ArchiveWorkspace,
        context: &egui::Context,
        shell: &NativeShell,
    ) {
        let native_window_id = shell.window_id();
        let file_panel = shell.active_file_panel();
        let alert_sheet = shell.active_alert_sheet();
        let filename_review_window_id = shell.filename_review_window_id();
        #[cfg(any(target_os = "macos", windows))]
        let extraction_progress_window_ids = shell.extraction_progress_window_ids();
        #[cfg(target_os = "linux")]
        let extraction_progress_pid = shell.linux_extraction_progress_pid();
        #[cfg(target_os = "macos")]
        let extraction_form_window_ids = shell.extraction_form_window_ids();
        #[cfg(target_os = "macos")]
        workspace.capture_extraction_form_name(
            extraction_form_window_ids.and_then(|_| shell.capture_extraction_folder_name()),
        );
        #[cfg(target_os = "macos")]
        let extraction_conflict_window_ids = shell.extraction_conflict_window_ids();
        #[cfg(windows)]
        let extraction_form_window_ids = shell.windows_extraction_form_ids();
        #[cfg(windows)]
        let extraction_conflict_window_ids = shell.windows_extraction_conflict_ids();
        if matches!(self.phase, Phase::Finished) {
            return;
        }
        if cfg!(target_os = "macos") && native_window_id.is_none() {
            self.finish(
                Err("the required native macOS shell did not attach".into()),
                context,
            );
            return;
        }
        #[cfg(target_os = "macos")]
        if let Some(probe) = &mut self.outline_scroll {
            if self.started.elapsed() >= OUTLINE_DEADLINE {
                self.finish(Err("native outline capture timed out".into()), context);
                return;
            }
            let Some(window_id) = native_window_id else {
                self.finish(
                    Err("native outline capture has no owned window".into()),
                    context,
                );
                return;
            };
            match probe.observe(workspace, context, window_id) {
                Ok(true) => self.finish(Ok(()), context),
                Ok(false) => {}
                Err(error) => self.finish(Err(error), context),
            }
            return;
        }
        if matches!(self.phase, Phase::Closing) {
            if let Some((scope, limit)) =
                capture_timeout(self.started.elapsed(), self.scene_started.elapsed())
            {
                self.finish(
                    Err(format!(
                        "native capture exceeded the {scope} limit of {} seconds while closing after the last scene",
                        limit.as_secs()
                    )),
                    context,
                );
                return;
            }
            match workspace.finish_native_capture(context) {
                Ok(true) => self.finish(Ok(()), context),
                Ok(false) => context.request_repaint_after(Duration::from_millis(25)),
                Err(error) => self.finish(Err(error), context),
            }
            return;
        }
        if let Some((scope, limit)) =
            capture_timeout(self.started.elapsed(), self.scene_started.elapsed())
        {
            let viewport = context.input(|input| input.viewport().clone());
            self.finish(
                Err(format!(
                    "native capture exceeded the {scope} limit of {} seconds at {} (zoom {}, inner rect {:?}, focused {:?}, pane widths {:?}; {})",
                    limit.as_secs(),
                    Scene::ALL[self.scene_index].name(),
                    context.zoom_factor(),
                    viewport.inner_rect,
                    viewport.focused,
                    workspace.capture_pane_widths(),
                    workspace.capture_wait_state()
                )),
                context,
            );
            return;
        }
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Failed(error) => {
                    self.finish(Err(error), context);
                    return;
                }
                Event::Painted => {
                    let Phase::AwaitingPaint(ready) =
                        std::mem::replace(&mut self.phase, Phase::Preparing)
                    else {
                        self.finish(
                            Err("unexpected native paint acknowledgement".into()),
                            context,
                        );
                        return;
                    };
                    self.phase = Phase::Painted(ready);
                }
                Event::Saved => {
                    if Scene::ALL[self.scene_index] == Scene::MoveDrag
                        && let Some(pos) = self.move_drop_position.take()
                    {
                        self.pending_input.push_back(egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        });
                        // Leave the window so no hover tooltip covers the
                        // result and no control looks pointed at.
                        self.pending_input.push_back(egui::Event::PointerGone);
                    }
                    let current = Scene::ALL[self.scene_index];
                    if current == Scene::ExtractProgress {
                        #[cfg(target_os = "macos")]
                        if !extraction_progress_window_ids.is_some_and(|(window, _)| {
                            shell.capture_cancel_extraction_progress(window)
                        }) {
                            self.finish(
                                Err("could not activate the observed AppKit Cancel button".into()),
                                context,
                            );
                            return;
                        }
                        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
                        workspace.capture_cancel_destination_check(context);
                    }
                    #[cfg(not(any(windows, target_os = "linux")))]
                    if current == Scene::ExtractWritingProgress {
                        #[cfg(target_os = "macos")]
                        if !extraction_progress_window_ids.is_some_and(|(window, _)| {
                            shell.capture_background_extraction_progress(window)
                        }) {
                            self.finish(
                                Err("could not activate the observed AppKit background button"
                                    .into()),
                                context,
                            );
                            return;
                        }
                        #[cfg(not(any(windows, target_os = "macos")))]
                        if let Some(position) =
                            workspace.capture_background_extraction_button(context)
                        {
                            self.queue_click(position, egui::PointerButton::Primary);
                        } else {
                            self.finish(
                                Err("the extraction progress background button is unavailable"
                                    .into()),
                                context,
                            );
                            return;
                        }
                    }
                    if let Err(error) = self.resize_for_workspace_capture(current, context, shell) {
                        self.finish(Err(error), context);
                        return;
                    }
                    if matches!(
                        current,
                        Scene::EntryMenu
                            | Scene::BackgroundMenu
                            | Scene::UnselectedRowMenu
                            | Scene::DarkRowMenu
                    ) || current.continues_menu()
                    {
                        // A native menu closes through the shell's dismiss
                        // check once the scene is acknowledged. A drawn
                        // menu the next scene continues stays open, and
                        // the pointer leaves the window so only the keyboard
                        // moves its highlight.
                        if !Scene::ALL
                            .get(self.scene_index + 1)
                            .is_some_and(|next| next.continues_menu())
                        {
                            workspace.capture_close_context_menu();
                        }
                        self.pending_input.push_back(egui::Event::PointerGone);
                    }
                    self.scene_index += 1;
                    self.scene_started = Instant::now();
                    self.current_scene.set(self.scene_index);
                    if self.scene_index == Scene::ALL.len() {
                        // The last scene's panel or alert is answered as
                        // usual; then the workspace runs its normal
                        // window-close cleanup.
                        self.phase = Phase::Closing;
                        self.panel_to_cancel = self.panel_window_id.take();
                        self.alert_to_cancel = self.alert_window_id.take();
                        context.request_repaint();
                        return;
                    }
                    self.phase = Phase::Preparing;
                    if self.panel_window_id.is_some() {
                        self.panel_to_cancel = self.panel_window_id.take();
                        context.request_repaint();
                        return;
                    }
                    if self.alert_window_id.is_some() {
                        self.alert_to_cancel = self.alert_window_id.take();
                        context.request_repaint();
                        return;
                    }
                }
            }
        }
        let scene = Scene::ALL[self.scene_index];
        #[cfg(target_os = "macos")]
        if scene == Scene::RestoredWorkspace
            && let Err(error) = self.pane_motion.verify_state(workspace, context)
        {
            self.finish(Err(error), context);
            return;
        }
        if matches!(self.phase, Phase::AwaitingPaint(_) | Phase::Saving) {
            context.request_repaint_after(Duration::from_millis(50));
            return;
        }
        if !self.workspace_capture_size_is_ready(scene, context, shell) {
            context.request_repaint_after(Duration::from_millis(25));
            return;
        }
        #[cfg(target_os = "macos")]
        if scene == Scene::RestoredWorkspace {
            let Some(fractions) = workspace.capture_pane_fractions() else {
                context.request_repaint();
                return;
            };
            match self.pane_motion.observe(
                workspace,
                fractions,
                workspace.capture_pane_widths(),
                context,
            ) {
                Ok(true) => {}
                Ok(false) => return,
                Err(error) => {
                    self.finish(Err(error), context);
                    return;
                }
            }
        }
        if !workspace.capture_panes_settled() {
            context.request_repaint_after(Duration::from_millis(25));
            return;
        }
        if scene == Scene::SaveReviewExpired && alert_sheet.is_some() {
            context.request_repaint_after(Duration::from_millis(25));
            return;
        }
        #[cfg(target_os = "macos")]
        if scene == Scene::SaveReviewExpired
            && !self.save_review_focus_requested
            && context.input(|input| input.viewport().focused != Some(true))
        {
            // Hosted macOS can leave the app inactive after dismissing the
            // sheet. Request focus once and let the scene verify its return.
            self.save_review_focus_requested = true;
            context.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        // A visible radio can still move while egui smooths an earlier wheel
        // event. Drain queued input and finish that scroll action before using
        // its rectangle for another wheel, a click, or screenshot readiness.
        // ScrollArea consumes smooth_scroll_delta during show; is_scrolling
        // retains the action's state after the widgets have been laid out.
        if matches!(scene, Scene::FilenameConflict | Scene::FilenameSelected)
            && (!self.pending_input.is_empty() || context.input(|input| input.is_scrolling()))
        {
            context.request_repaint_after(Duration::from_millis(25));
            return;
        }
        // A menu scene is ready only with the menu its own click opened: a
        // native menu from the previous scene closes asynchronously.
        let menu_clicked = match scene {
            Scene::EntryMenu => self.entry_menu_click_sent,
            Scene::BackgroundMenu => self.background_menu_click_sent,
            Scene::DarkRowMenu => self.dark_menu_click_sent,
            Scene::UnselectedRowMenu => matches!(self.unselected_menu_row, Some((_, true))),
            _ => true,
        };
        #[cfg(target_os = "macos")]
        if scene == Scene::ExtractConflicts {
            match self.extraction_replay {
                ExtractionReplay::Continue => {
                    if let Some((options_window, parent)) = extraction_form_window_ids
                        && Some(parent) == native_window_id
                        && shell.capture_continue_extraction_form(options_window)
                    {
                        self.extraction_replay = ExtractionReplay::Confirm { options_window };
                    }
                    context.request_repaint_after(Duration::from_millis(25));
                    return;
                }
                ExtractionReplay::Confirm { options_window } => {
                    if let Some(alert) = &alert_sheet
                        && Some(alert.parent_window_id) == native_window_id
                        && alert.default_button.as_deref() == Some("Extract")
                        && workspace
                            .capture_pending_alert()
                            .is_some_and(|content| content.question == "Extract archive entries")
                        && shell.answer_alert_sheet(alert.window_id, 0)
                    {
                        self.extraction_replay = ExtractionReplay::Confirmed {
                            options_window,
                            alert_window: alert.window_id,
                        };
                    }
                    context.request_repaint_after(Duration::from_millis(25));
                    return;
                }
                ExtractionReplay::Confirmed { .. } => {
                    if let Some((_, parent)) = extraction_conflict_window_ids
                        && Some(parent) == native_window_id
                        && let Some(row) = workspace.capture_extraction_conflict_row()
                    {
                        shell.capture_choose_extraction_conflict(row);
                        context.request_repaint_after(Duration::from_millis(25));
                        return;
                    }
                }
            }
        }
        // The capture window has no file clipboard, so no scene reads or
        // changes the runner's clipboard. Collect Mode watches the system
        // clipboard: its scenes, the last of the run, get the platform's
        // file clipboard, as a desktop window does.
        if matches!(scene, Scene::CollectMode | Scene::ArchiveFromCollection)
            && !self.collect_clipboard_installed
        {
            self.collect_clipboard_installed = true;
            workspace.set_file_clipboard(crate::file_clipboard::support());
        }
        let prepared = match workspace.prepare_native_capture(scene, context, &self.saved_copy) {
            Ok(_) if !workspace.capture_panes_settled() => {
                context.request_repaint_after(Duration::from_millis(25));
                return;
            }
            Ok(Some(_)) if !menu_clicked => Ok(None),
            prepared => prepared,
        };
        let ready = match prepared {
            Ok(Some(ready)) => ready,
            Ok(None) => {
                if self.pending_input.is_empty()
                    && let Some(interaction) =
                        workspace.capture_filename_interaction(scene, context)
                {
                    match interaction {
                        FilenameInteraction::Click(position) => {
                            self.queue_click(position, egui::PointerButton::Primary)
                        }
                        FilenameInteraction::Key(key, modifiers) => {
                            self.queue_key(key, modifiers, native_window_id.is_some());
                        }
                        #[cfg(target_os = "macos")]
                        FilenameInteraction::Native(action) => {
                            self.native_filename_action = Some(action);
                        }
                    }
                }
                if matches!(scene, Scene::FilenameConflict | Scene::FilenameSelected)
                    && self.pending_input.is_empty()
                    && let Some((control, clip)) = workspace
                        .capture_filename_control()
                        .or_else(|| workspace.capture_filename_disclosure())
                {
                    if !clip.contains_rect(control) {
                        self.pending_input
                            .push_back(egui::Event::PointerMoved(clip.center()));
                        self.pending_input.push_back(egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(
                                0.0,
                                (clip.center().y - control.center().y).clamp(-600.0, 600.0),
                            ),
                            phase: egui::TouchPhase::Move,
                            source: egui::MouseWheelSource::Wheel,
                            modifiers: egui::Modifiers::NONE,
                        });
                    } else if workspace.capture_filename_control().is_none() {
                        self.queue_click(control.center(), egui::PointerButton::Primary);
                    } else if scene == Scene::FilenameSelected && !self.filename_selection_sent {
                        self.filename_selection_sent = true;
                        let pos = control.center();
                        self.pending_input.push_back(egui::Event::PointerMoved(pos));
                        for pressed in [true, false] {
                            self.pending_input.push_back(egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            });
                        }
                    }
                }
                if self.pending_input.is_empty()
                    && let Some(key) = workspace.capture_menu_key(scene)
                {
                    self.queue_key(key, egui::Modifiers::NONE, false);
                }
                if scene == Scene::EntryMenu
                    && !self.entry_menu_click_sent
                    && !workspace.capture_menu_pending()
                    && let Some(pos) = workspace.capture_entry_menu_position()
                {
                    self.entry_menu_click_sent = true;
                    self.queue_click(pos, egui::PointerButton::Secondary);
                }
                if scene == Scene::BackgroundMenu
                    && !self.background_menu_click_sent
                    && workspace.capture_idle()
                    && !workspace.capture_menu_pending()
                    && let Some(pos) = workspace.capture_background_menu_position()
                {
                    self.background_menu_click_sent = true;
                    self.queue_click(pos, egui::PointerButton::Secondary);
                }
                if scene == Scene::DarkRowMenu
                    && !self.dark_menu_click_sent
                    && !workspace.capture_menu_pending()
                    && let Some(pos) = workspace.capture_dark_menu_position(context)
                {
                    self.dark_menu_click_sent = true;
                    self.queue_click(pos, egui::PointerButton::Secondary);
                }
                if scene == Scene::UnselectedRowMenu
                    && workspace.capture_idle()
                    && !workspace.capture_menu_pending()
                {
                    match &mut self.unselected_menu_row {
                        None => {
                            if let Some((selected, clicked)) = workspace.capture_file_rows()
                                && workspace.capture_select_row_path(&selected)
                            {
                                self.unselected_menu_row = Some((clicked, false));
                            }
                        }
                        Some((clicked, sent)) if !*sent => {
                            // After the selection's preview has settled, so
                            // the rows take the click.
                            if let Some(pos) = workspace.capture_row_center(clicked) {
                                *sent = true;
                                self.queue_click(pos, egui::PointerButton::Secondary);
                            }
                        }
                        Some(_) => {}
                    }
                }
                // Start on the name, then move in steps so the folder
                // row observes the file drag payload.
                if scene == Scene::MoveDrag
                    && self.move_drop_position.is_none()
                    && self.pending_input.is_empty()
                    && let Some((source, target)) = workspace.capture_move_rows()
                {
                    self.move_drop_position = Some(target);
                    self.pending_input
                        .push_back(egui::Event::PointerMoved(source));
                    self.pending_input.push_back(egui::Event::PointerButton {
                        pos: source,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    });
                    for step in 1..=4 {
                        self.pending_input.push_back(egui::Event::PointerMoved(
                            source.lerp(target, step as f32 / 4.0),
                        ));
                    }
                }
                // The editor selects the name without its extension: the
                // typed name replaces it, and Return commits it.
                let typed = match scene {
                    _ if !workspace.capture_rename_active() => None,
                    Scene::StagedRename if !self.rename_input_sent => {
                        self.rename_input_sent = true;
                        Some("Handbook")
                    }
                    Scene::DirectModeRename if !self.direct_rename_input_sent => {
                        self.direct_rename_input_sent = true;
                        Some("Changes")
                    }
                    _ => None,
                };
                if let Some(name) = typed {
                    self.pending_input.push_back(egui::Event::Text(name.into()));
                    for pressed in [true, false] {
                        self.pending_input.push_back(egui::Event::Key {
                            key: egui::Key::Enter,
                            physical_key: None,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                            repeat: false,
                        });
                    }
                }
                context.request_repaint_after(Duration::from_millis(25));
                return;
            }
            Err(error) => {
                self.finish(Err(error), context);
                return;
            }
        };
        if scene.is_alert() {
            let mut metadata = scene_metadata(scene, &ready, context, native_window_id);
            metadata["capture_kind"] = json!("native-alert-request");
            metadata["rendered_frames_after_ready"] = json!(0);
            if cfg!(target_os = "macos") {
                let Some(alert) = alert_sheet else {
                    context.request_repaint_after(Duration::from_millis(25));
                    return;
                };
                // A question of New Archive belongs to its window.
                #[cfg(target_os = "macos")]
                let alert_parent = if scene == Scene::NewArchiveNameTaken {
                    self.form_window_id
                } else {
                    native_window_id.map(u64::from)
                };
                #[cfg(not(target_os = "macos"))]
                let alert_parent = native_window_id.map(u64::from);
                if alert.window_id == 0
                    || alert.window_id == alert.parent_window_id
                    || Some(u64::from(alert.parent_window_id)) != alert_parent
                {
                    self.finish(
                        Err("native alert sheet identifiers are invalid".into()),
                        context,
                    );
                    return;
                }
                self.alert_answer = match scene {
                    Scene::AppleDoubleReview
                    | Scene::AppleDoubleReport
                    | Scene::EditorUpdate
                    | Scene::EditorAddReview
                    | Scene::EditorExtractReview
                    | Scene::EditorExtractReport
                    | Scene::MemoryExtracted
                    | Scene::ExtractUnreadReport
                    | Scene::ExtractDamagedReport
                    | Scene::ExtractGuessedName
                    | Scene::MessageExportReport
                    | Scene::TestFailure => AlertAnswer::Button(0),
                    Scene::MemoryExtractCancel => AlertAnswer::Escape,
                    Scene::MemoryOpenAlert
                    | Scene::MemoryAlert
                    | Scene::MemoryExtractAlert
                    | Scene::MemoryTestCompleted => AlertAnswer::Return,
                    // A save review that replaces a file makes Cancel the
                    // default button, and Escape still has to choose it.
                    Scene::RarSaveReview | Scene::ConversionReview | Scene::AppArchiveChange => {
                        AlertAnswer::Escape
                    }
                    // The password sheet has OK then Cancel.
                    Scene::EncryptedOpenPassword | Scene::WrongPasswordRetry => {
                        AlertAnswer::Button(1)
                    }
                    // Keep…, Cancel, Delete and Recover…, Cancel, Discard:
                    // Cancel keeps the copies.
                    Scene::ChangedCopyQuestion | Scene::RecoveryAlert => AlertAnswer::Button(1),
                    // Rebuild, Cancel, Rebuild into Folder…; Save as “…”,
                    // Cancel, Change Name…: Cancel writes nothing.
                    Scene::NewArchiveNameTaken | Scene::RebuildVolumesCheck => {
                        AlertAnswer::Button(1)
                    }
                    // Apply to Files, Cancel and the other choices: Cancel
                    // keeps the setting, and writes nothing.
                    Scene::MacMetadata | Scene::MacMetadataQuestion => AlertAnswer::Button(1),
                    // A report: OK comes first and is the default.
                    Scene::RepairResult => AlertAnswer::Button(0),
                    _ => AlertAnswer::Button(1),
                };
                metadata["capture_api"] =
                    json!("AppKit sheet observation; external native window capture required");
                if scene == Scene::NewArchiveNameTaken {
                    metadata["form_window_id"] = json!(alert_parent);
                }
                metadata["native_alert"] = json!({
                    "window_id": alert.window_id,
                    "parent_window_id": alert.parent_window_id,
                    "default_button": alert.default_button,
                    // Scene 50 waits for the review to expire instead.
                    "answer": if scene == Scene::SaveReview {
                        "expiry".to_owned()
                    } else {
                        self.alert_answer.to_string()
                    },
                });
                if scene != Scene::SaveReview {
                    self.alert_window_id = Some(alert.window_id);
                }
            } else {
                metadata["capture_api"] = json!(
                    "native alert request; external OS ownership and pixel observation required"
                );
                // Windows captions the task dialog "ArcForge", and so does
                // the GTK alert helper; zenity 4, its fallback, uses the
                // question as heading and window title. Every password
                // prompt, zenity's form included, is captioned "ArcForge".
                let expected_title = if cfg!(windows)
                    || scene.asks_password()
                    || arcforge_ui_egui::gtk_alert::helper().is_some()
                {
                    "ArcForge".to_owned()
                } else {
                    match workspace.capture_pending_alert() {
                        Some(alert) => arcforge_ui_egui::zenity::caption(&alert),
                        None => {
                            self.finish(Err("the alert request has no question".into()), context);
                            return;
                        }
                    }
                };
                metadata["native_alert"] = json!({
                    "observation": "external",
                    "expected_title": expected_title,
                });
            }
            self.phase = Phase::Saving;
            if let Err(error) = self.writer.try_send(Shot {
                scene,
                image: None,
                metadata,
            }) {
                self.finish(
                    Err(format!("native alert writer was unavailable: {error}")),
                    context,
                );
            }
            return;
        }
        if scene.is_panel() {
            let mut metadata = scene_metadata(scene, &ready, context, native_window_id);
            metadata["capture_kind"] = json!("native-panel-request");
            metadata["rendered_frames_after_ready"] = json!(0);
            #[cfg(target_os = "macos")]
            {
                let Some(panel) = file_panel else {
                    context.request_repaint_after(Duration::from_millis(25));
                    return;
                };
                if panel.window_id == 0
                    || panel.parent_window_id == 0
                    || panel.window_id == panel.parent_window_id
                    || Some(panel.parent_window_id) != native_window_id
                    || panel.is_open != (scene == Scene::OpenPanel)
                {
                    self.finish(
                        Err("native file panel kind or identifiers are invalid".into()),
                        context,
                    );
                    return;
                }
                metadata["capture_api"] =
                    json!("AppKit sheet observation; external native window capture required");
                metadata["native_panel"] = json!({
                    "class": if panel.is_open { "NSOpenPanel" } else { "NSSavePanel" },
                    "window_id": panel.window_id,
                    "parent_window_id": panel.parent_window_id,
                    // New Archive's Format pop-up, read from the sheet.
                    "formats": panel.formats,
                    "selected_format": panel.selected_format,
                });
                self.panel_window_id = Some(panel.window_id);
            }
            #[cfg(not(target_os = "macos"))]
            {
                metadata["capture_api"] = json!(
                    "native picker request; external OS ownership and pixel observation required"
                );
                let title = metadata["native_picker_title"].clone();
                metadata["native_panel"] = json!({
                    "observation": "external",
                    "expected_title": title,
                });
            }
            self.phase = Phase::Saving;
            if let Err(error) = self.writer.try_send(Shot {
                scene,
                image: None,
                metadata,
            }) {
                self.finish(
                    Err(format!("native panel writer was unavailable: {error}")),
                    context,
                );
            }
            return;
        }
        #[cfg(not(target_os = "macos"))]
        if let Some(panel) = file_panel {
            let _ = (panel.window_id, panel.parent_window_id, panel.is_open);
        }
        let visible = context.input(|input| {
            let viewport = input.viewport();
            viewport.minimized != Some(true) && viewport.occluded != Some(true)
        });
        if !visible {
            self.finish(
                Err("native capture window became minimized or occluded".into()),
                context,
            );
            return;
        }
        let native_filename_review = cfg!(target_os = "macos")
            && matches!(&ready, ReadyScene::FilenameWorkflow(workflow) if workflow.review_open);
        if native_filename_review && filename_review_window_id.is_none() {
            context.request_repaint_after(Duration::from_millis(25));
            return;
        }
        #[cfg(any(target_os = "macos", windows))]
        if matches!(scene, Scene::ExtractSimple | Scene::ExtractOptions)
            && extraction_form_window_ids.is_none()
        {
            context.request_repaint_after(Duration::from_millis(25));
            return;
        }
        #[cfg(any(target_os = "macos", windows))]
        if scene == Scene::ExtractProgressCanceled
            && (extraction_progress_window_ids.is_some() || extraction_form_window_ids.is_some())
        {
            context.request_repaint_after(Duration::from_millis(25));
            return;
        }
        #[cfg(any(target_os = "macos", windows))]
        if matches!(
            scene,
            Scene::ExtractProgress | Scene::ExtractWritingProgress
        ) && extraction_progress_window_ids.is_none()
        {
            context.request_repaint_after(Duration::from_millis(25));
            return;
        }
        #[cfg(target_os = "linux")]
        if matches!(
            scene,
            Scene::ExtractProgress | Scene::ExtractWritingProgress
        ) && extraction_progress_pid.is_none()
        {
            context.request_repaint_after(Duration::from_millis(25));
            return;
        }
        #[cfg(any(target_os = "macos", windows))]
        let settings_page =
            cfg!(windows) && matches!(scene, Scene::SortedFormats | Scene::MacMetadataSetting);
        #[cfg(any(target_os = "macos", windows))]
        let form_ready = if settings_page {
            workspace.form_window_open(arcforge_ui_egui::FormWindow::Settings)
                && self.form_window_id.is_none()
        } else {
            self.form_window_id.is_some()
        };
        #[cfg(any(target_os = "macos", windows))]
        if shows_form(scene) && !form_ready {
            context.request_repaint_after(Duration::from_millis(25));
            return;
        }
        #[cfg(any(target_os = "macos", windows))]
        if scene == Scene::Operations && extraction_progress_window_ids.is_some() {
            context.request_repaint_after(Duration::from_millis(25));
            return;
        }
        #[cfg(any(target_os = "macos", windows))]
        if scene == Scene::ExtractConflicts && extraction_conflict_window_ids.is_none() {
            context.request_repaint_after(Duration::from_millis(25));
            return;
        }
        match &self.phase {
            Phase::Preparing => {
                self.phase = Phase::AwaitingPaint(ready);
                let sender = self.event_sender.clone();
                let repaint = context.clone();
                context.request_screenshot(move |_pixels| {
                    let _ = sender.try_send(Event::Painted);
                    repaint.request_repaint();
                });
                context.request_repaint();
            }
            Phase::Painted(previous) if previous == &ready => {
                let mut metadata = scene_metadata(scene, &ready, context, native_window_id);
                if native_filename_review {
                    metadata["native_filename_review"] = json!({
                        "window_id": filename_review_window_id,
                        "parent_window_id": native_window_id,
                    });
                }
                #[cfg(any(target_os = "macos", windows))]
                if matches!(scene, Scene::ExtractSimple | Scene::ExtractOptions)
                    && let Some((sheet, parent)) = extraction_form_window_ids
                {
                    metadata["native_extraction_form"] = json!({
                        "window_id": sheet,
                        "parent_window_id": parent,
                    });
                    #[cfg(target_os = "macos")]
                    {
                        metadata["native_extraction_form"]["folder_name"] =
                            json!(shell.capture_extraction_folder_name());
                    }
                }
                #[cfg(target_os = "macos")]
                if scene == Scene::ExtractConflicts
                    && let ExtractionReplay::Confirmed {
                        options_window,
                        alert_window,
                    } = self.extraction_replay
                {
                    metadata["native_extraction_replay"] = json!({
                        "options_window_id": options_window,
                        "confirmation_window_id": alert_window,
                    });
                }
                #[cfg(any(target_os = "macos", windows))]
                if scene == Scene::ExtractConflicts
                    && let Some((sheet, parent)) = extraction_conflict_window_ids
                {
                    metadata["native_extraction_conflicts"] = json!({
                        "window_id": sheet,
                        "parent_window_id": parent,
                    });
                }
                #[cfg(any(target_os = "macos", windows))]
                if matches!(
                    scene,
                    Scene::ExtractProgress | Scene::ExtractWritingProgress
                ) && let Some((sheet, parent)) = extraction_progress_window_ids
                {
                    metadata["native_extraction_progress"] = json!({
                        "window_id": sheet,
                        "parent_window_id": parent,
                    });
                }
                #[cfg(any(target_os = "macos", windows))]
                if settings_page {
                    metadata["settings_in_workspace"] = json!(true);
                } else if shows_form(scene) {
                    metadata["form_window_id"] = json!(self.form_window_id);
                }
                #[cfg(target_os = "linux")]
                if matches!(
                    scene,
                    Scene::ExtractProgress | Scene::ExtractWritingProgress
                ) && let Some(pid) = extraction_progress_pid
                {
                    metadata["linux_extraction_progress_pid"] = json!(pid);
                }
                metadata["pane_widths_points"] = json!(workspace.capture_pane_widths());
                if scene == Scene::FilteredWorkspace {
                    let (applied, files) = workspace.capture_archive_filter();
                    metadata["archive_query"] = json!(applied);
                    metadata["visible_files"] = json!(files);
                }
                if matches!(
                    scene,
                    Scene::Text | Scene::FilteredWorkspace | Scene::RestoredWorkspace
                ) {
                    metadata["preview_rows_points"] = json!(
                        workspace
                            .capture_preview_rows()
                            .map(|rect| [rect.min.x, rect.min.y, rect.max.x, rect.max.y])
                    );
                }
                metadata["native_titlebar_inset_points"] =
                    json!(workspace.capture_native_titlebar_inset());
                #[cfg(target_os = "macos")]
                if scene == Scene::RestoredWorkspace {
                    metadata["pane_motion"] = self.pane_motion.report();
                }
                // Record the system title for matching the window in the compositor.
                #[cfg(not(target_os = "macos"))]
                {
                    metadata["window_title"] = json!(workspace.portable_window_title());
                }
                #[cfg(windows)]
                {
                    metadata["integrated_title_bar"] =
                        json!(workspace.capture_windows_integrated_title_bar());
                }
                self.phase = Phase::Saving;
                let writer = self.writer.clone();
                let sender = self.event_sender.clone();
                let repaint = context.clone();
                context.request_screenshot(move |image| {
                    if let Err(error) = writer.try_send(Shot {
                        scene,
                        image: Some(image),
                        metadata,
                    }) {
                        let _ = sender.try_send(Event::Failed(format!(
                            "capture writer did not accept rendered pixels: {error}"
                        )));
                    }
                    repaint.request_repaint();
                });
                context.request_repaint();
            }
            Phase::Painted(_) => self.finish(
                Err("workspace state changed between rendered capture frames".into()),
                context,
            ),
            _ => {}
        }
    }

    fn finish(&mut self, result: Result<(), String>, context: &egui::Context) {
        if let Ok(mut outcome) = self.outcome.lock() {
            *outcome = Some(result);
        }
        self.phase = Phase::Finished;
        // Closes a native menu that is still open.
        self.current_scene.set(usize::MAX);
        self.panel_to_cancel = self.panel_window_id.take();
        self.alert_to_cancel = self.alert_window_id.take();
        context.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub(crate) fn take_panel_to_cancel(&mut self) -> Option<u32> {
        self.panel_to_cancel.take()
    }

    /// The alert sheet and how to answer it after capture.
    pub(crate) fn take_alert_to_cancel(&mut self) -> Option<(u32, AlertAnswer)> {
        self.alert_to_cancel
            .take()
            .map(|alert| (alert, self.alert_answer))
    }

    /// The shell could not answer the captured alert; stop now instead of
    /// waiting for the scene deadline.
    pub(crate) fn alert_not_answered(&mut self, alert_id: u32, context: &egui::Context) {
        if !self.finished() {
            self.finish(
                Err(format!(
                    "the native alert sheet {alert_id} could not be answered"
                )),
                context,
            );
        }
    }

    pub(crate) fn finished(&self) -> bool {
        matches!(self.phase, Phase::Finished)
    }

    pub(crate) fn feed_input(&mut self, input: &mut egui::RawInput) {
        if let Some(event) = self.pending_input.pop_front() {
            input.events.push(event);
        }
    }

    fn queue_key(&mut self, key: egui::Key, modifiers: egui::Modifiers, native_menu: bool) {
        // AppKit owns history commands while its menu is attached. Raw egui
        // input cannot reach that menu; select its native Undo/Redo item.
        // This verifies native-menu actions, not macOS keyboard delivery.
        if native_menu
            && key == egui::Key::Z
            && (modifiers == egui::Modifiers::COMMAND
                || modifiers == egui::Modifiers::COMMAND | egui::Modifiers::SHIFT)
        {
            self.native_history_shortcut = Some(modifiers.shift);
            return;
        }
        for pressed in [true, false] {
            self.pending_input.push_back(egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            });
        }
    }

    pub(crate) fn service_native_capture_input(
        &mut self,
        shell: &super::platform::NativeShell,
        context: &egui::Context,
    ) {
        #[cfg(target_os = "macos")]
        if let Err(error) = self.pane_motion.dispatch(shell) {
            self.finish(Err(error), context);
            return;
        }
        #[cfg(target_os = "macos")]
        if let Some(action) = self.native_filename_action.take()
            && !shell.capture_filename_review(action)
        {
            self.finish(
                Err(format!("native filename review did not accept {action:?}")),
                context,
            );
            return;
        }
        #[cfg(target_os = "macos")]
        if self.native_history_shortcut.is_some() {
            // After the filename review closes, hosted macOS can leave the
            // document inactive. Keep the action until focus returns, within
            // the scene deadline. AppKit still has to enable and route it.
            if self.finished() {
                return;
            }
            if context.input(|input| input.viewport().focused != Some(true)) {
                if !self.history_focus_requested {
                    self.history_focus_requested = true;
                    context.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                context.request_repaint_after(Duration::from_millis(25));
                return;
            }
            self.history_focus_requested = false;
        }
        if let Some(redo) = self.native_history_shortcut.take()
            && let Err(error) = shell.capture_history_menu_action(redo)
        {
            self.finish(Err(error), context);
        }
    }

    fn queue_click(&mut self, pos: egui::Pos2, button: egui::PointerButton) {
        self.pending_input.push_back(egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            self.pending_input.push_back(egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
    }
}

/// The platform type scale and list metrics the workspace uses.
fn type_metrics() -> Value {
    let metrics = arcforge_ui_egui::typography::METRICS;
    json!({
        "body": metrics.body,
        "small": metrics.small,
        "section": metrics.section,
        "heading": metrics.heading,
        "title": metrics.title,
        "mono": metrics.mono,
        "header": metrics.header,
        "list_row": metrics.list_row,
        "list_icon": metrics.list_icon,
        "sidebar_row": metrics.sidebar_row,
        "sidebar_icon": metrics.sidebar_icon,
        "indent": metrics.indent,
    })
}

/// The scene is about a window of its own beside the archive window.
#[cfg(any(target_os = "macos", windows))]
fn shows_form(scene: Scene) -> bool {
    matches!(
        scene,
        Scene::SortedFormats | Scene::ExtractNewNames | Scene::MacMetadataSetting
    ) || scene.shows_assistant() && !scene.is_alert()
}

fn assistant_page(page: &arcforge_ui_egui::native_capture::ReadyAssistant) -> serde_json::Value {
    json!({
        "window_title": page.window_title,
        "step": page.step,
        "question": page.question,
        "steps": page.steps,
        "texts": page.texts,
        "chosen": page.chosen,
        "status": page.status,
        "finish": page.finish,
        "can_finish": page.can_finish,
    })
}

fn scene_metadata(
    scene: Scene,
    ready: &ReadyScene,
    context: &egui::Context,
    native_window_id: Option<u32>,
) -> Value {
    let viewport = context.input(|input| {
        let viewport = input.viewport();
        let rectangle = |rect: Option<egui::Rect>| {
            rect.map(|rect| [rect.min.x, rect.min.y, rect.width(), rect.height()])
        };
        json!({
            "native_pixels_per_point": viewport.native_pixels_per_point,
            "inner_rect_points": rectangle(viewport.inner_rect),
            "outer_rect_points": rectangle(viewport.outer_rect),
            "focused": viewport.focused,
            "minimized": viewport.minimized,
            "occluded": viewport.occluded,
        })
    });
    let fonts = arcforge_ui_egui::typography::selection();
    let font = |face: arcforge_ui_egui::typography::FaceSelection| {
        json!({
            "source_path": face.source_path.to_string_lossy(),
            "embedded": face.embedded,
            "font_name": face.font_name,
            "face_index": face.face_index,
            "weight": face.weight,
            "variation_coordinates": face.variation_coordinates,
        })
    };
    let mut value = json!({
        "schema_version": 2,
        "scene": scene.name(),
        "capture_kind": "native-client-area",
        "native_window_chrome": false,
        "native_shell_attached": native_window_id.is_some(),
        "native_window_id": native_window_id,
        "capture_api": "egui::Context::request_screenshot",
        "renderer": if cfg!(target_os = "macos") { "eframe Metal" } else { "eframe Glow" },
        "rendered_frames_after_ready": 2,
        "os": std::env::consts::OS,
        "architecture": std::env::consts::ARCH,
        "process_id": std::process::id(),
        "unix_timestamp_seconds": SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|time| time.as_secs()),
        "pixels_per_point": context.pixels_per_point(),
        "ui_zoom": context.zoom_factor(),
        "theme": if context.global_style().visuals.dark_mode { "dark" } else { "light" },
        "viewport": viewport,
        "fonts": {
            "regular": font(fonts.regular),
            "semibold": font(fonts.semibold),
            "monospace": fonts.monospace.map(font),
        },
        "type_metrics": type_metrics(),
        "text_subpixel_binning": context.global_style().visuals.text_options.subpixel_binning,
    });
    match ready {
        ReadyScene::Listing {
            snapshot_id,
            scope,
            format,
            records,
            exported_bytes,
            picker_pending,
            picker_title,
        } => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(snapshot_id);
            value["listing_scope"] = json!(scope);
            value["listing_format"] = json!(format);
            value["listing_record_count"] = json!(records);
            value["listing_exported_bytes"] = json!(exported_bytes);
            value["native_picker_pending"] = json!(picker_pending);
            value["native_picker_title"] = json!(picker_title);
            value["listing_destination_source"] = json!(if exported_bytes.is_some() {
                "capture-controller"
            } else {
                "native-save-panel"
            });
        }
        ReadyScene::Preview(preview) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(preview.snapshot_id);
            value["metadata_revision"] = json!(preview.metadata_revision);
            value["selected_entry_id"] = json!(preview.entry_id);
            value["selected_entry_name"] = json!(preview.entry_name);
            value["preview_bytes"] = json!(preview.preview_bytes);
            value["preview_crc32_verified"] = json!(true);
            value["preview_image_size"] = json!(preview.image_size);
            value["preview_rendered"] = json!(preview.rendered);
            if preview.entry_menu_open {
                value["entry_context_menu_open"] = json!(true);
                value["entry_context_menu"] = json!({
                    "presentation": if preview.entry_menu_native { "native" } else { "drawn" },
                    "items": preview.entry_menu_items,
                });
            }
            if let Some(bytes) = preview.opened_copy_bytes {
                value["opened_copy_bytes"] = json!(bytes);
                value["system_open_succeeded"] = json!(true);
            }
        }
        ReadyScene::Comment(comment) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(comment.snapshot_id);
            value["archive_name"] = json!(comment.archive_name);
            value["comment_draft"] = json!(comment.draft);
            value["comment_editor_enabled"] = json!(comment.editor_enabled);
            value["selection_count"] = json!(comment.selection_count);
            value["document_dirty"] = json!(comment.dirty);
            value["workspace_error"] = json!(comment.error);
        }
        ReadyScene::Move(moved) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(moved.snapshot_id);
            value["archive_name"] = json!(moved.archive_name);
            value["dragged_rows"] = json!(moved.dragged);
            value["drop_target"] = json!(moved.drop_target);
            value["drop_target_expanded"] = json!(moved.drop_target_expanded);
            value["drop_group"] = json!(moved.drop_group);
            value["moved_entry"] = json!(moved.moved_entry);
            value["pending_renames"] = json!(moved.pending_renames);
            value["document_dirty"] = json!(moved.dirty);
            value["workspace_status"] = json!(moved.status);
            value["workspace_error"] = json!(moved.error);
        }
        ReadyScene::NewFolder(created) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(created.snapshot_id);
            value["archive_name"] = json!(created.archive_name);
            value["new_folder"] = json!(created.folder);
            value["rename_editor_text"] = json!(created.editor_text);
            value["new_folders"] = json!(created.new_folders);
            value["pending_renames"] = json!(created.pending_renames);
            value["document_dirty"] = json!(created.dirty);
            value["workspace_status"] = json!(created.status);
            value["workspace_error"] = json!(created.error);
        }
        ReadyScene::Copies(copies) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(copies.snapshot_id);
            value["archive_name"] = json!(copies.archive_name);
            value["staged_copies"] = json!(copies.copies);
            value["selected_staged"] = json!(copies.selected);
            value["marked_rows"] = json!(copies.marked_rows);
            value["document_dirty"] = json!(copies.dirty);
            value["workspace_status"] = json!(copies.status);
            value["workspace_error"] = json!(copies.error);
        }
        ReadyScene::BackgroundMenu(menu)
        | ReadyScene::UnselectedRowMenu(menu)
        | ReadyScene::DarkRowMenu(menu) => {
            let key = match ready {
                ReadyScene::BackgroundMenu(_) => "background_context_menu",
                ReadyScene::UnselectedRowMenu(_) => "unselected_row_context_menu",
                _ => "dark_row_context_menu",
            };
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(menu.snapshot_id);
            value["selection_count"] = json!(menu.selection_count);
            value["selected_paths"] = json!(menu.selected_paths);
            value["menu_anchor_path"] = json!(menu.anchor_path);
            value["menu_target_path"] = json!(menu.target_path);
            value[key] = json!({
                "presentation": if menu.native { "native" } else { "drawn" },
                "items": menu.items,
            });
            value["workspace_status"] = json!(menu.status);
            value["workspace_error"] = json!(menu.error);
        }
        ReadyScene::OpenWith(open_with) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(open_with.snapshot_id);
            value["open_with_submenu"] = json!({
                "presentation": "drawn",
                "title": open_with.title,
                "items": open_with.items,
                "listing": open_with.listing,
                "applications": open_with.applications,
                "focused": open_with.focused,
            });
            value["workspace_status"] = json!(open_with.status);
            value["workspace_error"] = json!(open_with.error);
        }
        ReadyScene::StagedChanges(changes) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(changes.snapshot_id);
            value["archive_name"] = json!(changes.archive_name);
            value["showing_changes"] = json!(changes.showing_changes);
            value["change_rows"] = json!(
                changes
                    .rows
                    .iter()
                    .map(|row| json!({"path": row.path, "mark": row.mark, "text": row.text}))
                    .collect::<Vec<_>>()
            );
            value["document_dirty"] = json!(changes.dirty);
            value["selected_path"] = json!(changes.selected_path);
            value["preview_shown"] = json!(changes.previewed);
            value["discard_prompt"] = json!(changes.discard_prompt);
            value["workspace_status"] = json!(changes.status);
            value["workspace_error"] = json!(changes.error);
        }
        ReadyScene::Extraction(extraction) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(extraction.snapshot_id);
            value["archive_name"] = json!(extraction.archive_name);
            value["selected_folders"] = json!(extraction.selected_folders);
            value["extraction_placement"] = json!(extraction.placement);
            value["extraction_destination"] = json!(extraction.destination);
            value["extraction_folder_name"] = json!(extraction.folder_name);
            value["extraction_top_level"] = json!(extraction.top_level);
            value["extraction_files"] = json!(extraction.files);
            value["extraction_folders"] = json!(extraction.folders);
            value["extraction_state"] = json!(extraction.state);
            value["extraction_expanded"] = json!(extraction.expanded);
            value["extraction_conflicts"] = json!(extraction.conflicts);
            value["extraction_chosen"] = json!(extraction.chosen);
            value["extraction_nothing_written"] = json!(extraction.nothing_written);
            value["workspace_status"] = json!(extraction.status);
            value["workspace_error"] = json!(extraction.error);
        }
        ReadyScene::Operations(operations) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(operations.snapshot_id);
            value["archive_name"] = json!(operations.archive_name);
            value["operations_button"] = json!(operations.button);
            value["operations"] = json!(operations.lines);
            value["worker_idle"] = json!(operations.worker_idle);
            value["extraction_job"] = json!(operations.extraction_job);
            value["archive_can_open"] = json!(operations.archive_can_open);
            value["workspace_status"] = json!(operations.status);
        }
        ReadyScene::ExtractionProgress(progress) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(progress.snapshot_id);
            value["archive_name"] = json!(progress.archive_name);
            value["extraction_progress_serial"] = json!(progress.serial);
            value["extraction_progress_canceled"] = json!(progress.canceled);
            value["extraction_nothing_written"] = json!(progress.bytes_written == 0);
            if let Some(job) = progress.extraction_job {
                value["extraction_job"] = json!(job);
                value["extraction_bytes_written"] = json!(progress.bytes_written);
            }
            value["workspace_status"] = json!(progress.status);
        }
        ReadyScene::FreshStart(fresh) => {
            value["archive_open"] = json!(false);
            value["native_picker_pending"] = json!(false);
            value["inspector_visible"] = json!(fresh.inspector_visible);
            value["workspace_status"] = json!(fresh.status);
            value["fresh_start"] = json!({
                "recent_archives": fresh.recent_archives,
                "startup_actions_enabled": fresh.startup_actions_enabled,
                "startup_actions": fresh.startup_actions,
                "native_startup_actions_in_view": fresh.native_startup_actions_in_view,
                "files_places": fresh.files_places,
            });
        }
        ReadyScene::Empty => {
            value["archive_open"] = json!(false);
            value["native_picker_pending"] = json!(false);
        }
        ReadyScene::SaveReview(review) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(review.archive_name);
            value["snapshot_id"] = json!(review.snapshot_id);
            value["staged_rename"] = json!(review.staged_path);
            value["workspace_status"] = json!(review.status);
            value["workspace_error"] = json!(review.error);
            if let Some(alert) = &review.alert {
                value["save_review"] = json!({
                    "question": alert.question,
                    "detail": alert.detail,
                    "actions": alert.actions,
                    "default_button": alert.default_button,
                });
            }
        }
        ReadyScene::MacMetadata { snapshot_id, alert } => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!("Field Notes.tar.gz");
            value["snapshot_id"] = json!(snapshot_id);
            value["mac_metadata"] = json!({
                "question": alert.question,
                "detail": alert.detail,
                "details": alert.details,
                "actions": alert.actions,
                "default_button": alert.default_button,
            });
        }
        ReadyScene::MetadataSetting(setting) => {
            value["metadata_setting"] = json!({
                "window_title": setting.title,
                "page": setting.page,
                "label": setting.label,
                "options": setting.options,
                "selected": setting.selected,
            });
        }
        ReadyScene::MetadataQuestion { snapshot_id, alert } => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!("Notes from Finder.zip");
            value["snapshot_id"] = json!(snapshot_id);
            value["metadata_question"] = json!({
                "question": alert.question,
                "detail": alert.detail,
                "actions": alert.actions,
                "default_button": alert.default_button,
            });
        }
        ReadyScene::DamagedPreview(preview) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(preview.archive_name);
            value["snapshot_id"] = json!(preview.snapshot_id);
            value["selected_entry_name"] = json!(preview.selected_entry);
            value["preview_image_size"] = json!(preview.image_size);
            value["damaged_preview"] = json!({
                "note": preview.note,
                "page_count": preview.page_count,
                "pages": preview.pages,
            });
        }
        ReadyScene::ConversionReview { snapshot_id, alert } => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!("workspace-demo.zip");
            value["snapshot_id"] = json!(snapshot_id);
            value["conversion_review"] = json!({
                "question": alert.question,
                "detail": alert.detail,
                "actions": alert.actions,
                "default_button": alert.default_button,
            });
        }
        ReadyScene::Formats(formats) => {
            value["format_list"] = json!({
                "window_title": formats.title,
                "search": formats.search,
                "sorted_by": formats.sorted_by,
                "descending": formats.descending,
                "formats": formats.formats,
            });
        }
        ReadyScene::OpenChoice(choice) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(choice.snapshot_id);
            value["open_choice"] = json!({
                "entry": choice.entry,
                "stand_in_app": choice.stand_in,
                "question": choice.alert.question,
                "detail": choice.alert.detail,
                "actions": choice.alert.actions,
                "default_button": choice.alert.default_button,
            });
        }
        ReadyScene::WriteLimits(alert) => {
            value["archive_open"] = json!(true);
            value["zip_write_limits"] = json!({
                "question": alert.question,
                "detail": alert.detail,
                "details": alert.details,
                "actions": alert.actions,
                "default_button": alert.default_button,
            });
        }
        ReadyScene::AddPicker(add) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(add.archive_name);
            value["native_picker_pending"] = json!(true);
            value["native_picker_title"] = json!("Add Files");
            value["snapshot_id"] = json!(add.snapshot_id);
            value["outline_rows"] = json!(add.rows);
        }
        ReadyScene::NewArchive(creation) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(creation.archive_name);
            value["snapshot_id"] = json!(creation.snapshot_id);
            value["document_dirty"] = json!(creation.document_dirty);
            value["staged_path"] = json!(creation.staged_path);
            value["workspace_status"] = json!(creation.status);
            value["workspace_error"] = json!(creation.error);
            if let Some(stream) = &creation.stream {
                value["provider"] = json!(stream.provider);
                value["format"] = json!(stream.format);
                value["outline_rows"] = json!(stream.entries);
                value["entry_codec"] = json!(stream.codec);
                value["entry_size_recorded"] = json!(stream.size_recorded);
                value["inspector_tab"] = json!(stream.inspector_tab);
                value["inspector_visible"] = json!(stream.inspector_visible);
                value["format_details"] = json!(stream.format_details);
            }
            if let Some(assistant) = &creation.assistant {
                value["new_archive_page"] = assistant_page(assistant);
            }
            if let Some(alert) = &creation.alert {
                value["new_archive_question"] = json!({
                    "question": alert.question,
                    "detail": alert.detail,
                    "details": alert.details,
                    "actions": alert.actions,
                    "default_button": alert.default_button,
                    "kind": alert.kind,
                });
            }
        }
        ReadyScene::Rar(rar) | ReadyScene::Tar(rar) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(rar.archive_name);
            value["snapshot_id"] = json!(rar.snapshot_id);
            value["metadata_revision"] = json!(rar.metadata_revision);
            value["provider"] = json!(rar.provider);
            value["format"] = json!(rar.format);
            value["entry_count"] = json!(rar.entries);
            value["selected_entry_name"] = json!(rar.selected_entry);
            value["entry_codec"] = json!(rar.entry_codec);
            value["entry_crc32"] = json!(rar.entry_crc32);
            value["preview_bytes"] = json!(rar.preview_bytes);
            value["preview_crc32_verified"] = json!(rar.preview_crc32_verified);
            value["selection_count"] = json!(rar.selection_count);
            value["inspector_tab"] = json!(rar.inspector_tab);
            value["inspector_visible"] = json!(rar.inspector_visible);
            value["inspector_layout"] = inspector_layout(rar.inspector_layout);
            value["entry_format_details"] = json!(rar.entry_details);
            value["format_details"] = json!(rar.format_details);
            value["implementation"] = json!(rar.implementation);
            value["unavailable_reasons"] = json!(rar.reasons);
            value["document_dirty"] = json!(rar.dirty);
            value["workspace_status"] = json!(rar.status);
            value["workspace_error"] = json!(rar.error);
        }
        ReadyScene::RarEdit(edit) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(edit.archive_name);
            value["snapshot_id"] = json!(edit.snapshot_id);
            value["metadata_revision"] = json!(edit.metadata_revision);
            value["provider"] = json!(edit.provider);
            value["format"] = json!(edit.format);
            value["entry_count"] = json!(edit.entries);
            value["outline_rows"] = json!(edit.rows);
            value["marked_rows"] = json!(edit.marked_rows);
            value["pending_deletions"] = json!(edit.pending_deletions);
            value["pending_renames"] = json!(edit.pending_renames);
            value["selected_entry_name"] = json!(edit.selected_entry);
            value["preview_bytes"] = json!(edit.preview_bytes);
            value["preview_crc32_verified"] = json!(edit.preview_bytes.is_some());
            value["inspector_tab"] = json!(edit.inspector_tab);
            value["inspector_visible"] = json!(edit.inspector_visible);
            value["inspector_layout"] = inspector_layout(edit.inspector_layout);
            value["archive_comment"] = json!(edit.comment);
            value["saved_status"] = json!(edit.saved_status);
            value["document_dirty"] = json!(edit.dirty);
            value["workspace_status"] = json!(edit.status);
            value["workspace_error"] = json!(edit.error);
            // The key the Windows and Linux observers read the buttons from.
            if let Some(alert) = &edit.alert {
                value["save_review"] = json!({
                    "question": alert.question,
                    "detail": alert.detail,
                    "details": alert.details,
                    "actions": alert.actions,
                    "default_button": alert.default_button,
                    "kind": alert.kind,
                });
            }
        }
        ReadyScene::FilesSidebar(files) => {
            value["archive_open"] = json!(files.archive_name.is_some());
            value["archive_name"] = json!(files.archive_name);
            value["snapshot_id"] = json!(files.snapshot_id);
            value["document_dirty"] = json!(files.dirty);
            value["files_place"] = json!({
                "label": files.place_label,
                "pinned": files.place_pinned,
                "expanded": files.place_expanded,
                "selected": files.place_selected,
                "status": files.place_status,
                "row_visible": files.place_row_visible,
            });
            value["files_rows"] = json!(files.rows);
            value["files_visible_rows"] = json!(files.visible_rows);
            value["files_archive_count"] = json!(files.archive_count);
            value["files_listing_complete"] = json!(files.listing_complete);
            value["files_error"] = json!(files.files_error);
            value["workspace_status"] = json!(files.status);
            value["workspace_error"] = json!(files.error);
        }
        ReadyScene::OpenStatus(open) => {
            // The open is still running: no document is shown.
            value["archive_open"] = json!(false);
            value["opening_archive"] = json!(open.archive_name);
            value["open_running"] = json!(open.opening);
            value["workspace_status"] = json!(open.status);
            value["workspace_error"] = json!(open.error);
            value["open_progress"] = json!({
                "bytes": open.read,
                "total_bytes": open.total,
                "decoded_bytes": open.decoded,
            });
        }
        ReadyScene::DirectMode(direct) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(direct.archive_name);
            value["snapshot_id"] = json!(direct.snapshot_id);
            value["direct_mode"] = json!(direct.on);
            value["direct_mode_indicator"] = json!(direct.indicator);
            value["window_subtitle"] = json!(direct.subtitle);
            value["archive_entries"] = json!(direct.entries);
            value["selected_entry_name"] = json!(direct.selected);
            value["preview_rendered"] = json!(direct.preview_rendered);
            value["document_dirty"] = json!(direct.dirty);
            value["workspace_status"] = json!(direct.status);
            value["workspace_error"] = json!(direct.error);
            if let Some(alert) = &direct.alert {
                value["direct_mode_alert"] = json!({
                    "question": alert.question,
                    "detail": alert.detail,
                    "actions": alert.actions,
                    "default_button": alert.default_button,
                    "kind": alert.kind,
                });
            }
        }
        ReadyScene::Collect(collect) => {
            value["archive_open"] = json!(false);
            value["collected_items"] = json!(collect.items);
            value["collect_indicator"] = json!(collect.indicator);
            // The capture controller put the files on the system clipboard
            // through ArcForge's file clipboard, as a file manager's Copy
            // does; Collect Mode's own look at the clipboard took them.
            value["collect_clipboard_source"] = json!("capture-controller");
            value["workspace_status"] = json!(collect.status);
            value["workspace_error"] = json!(collect.error);
            if let Some(assistant) = &collect.assistant {
                value["new_archive_page"] = assistant_page(assistant);
            }
        }
        ReadyScene::Nested(nested) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(nested.file_name);
            value["snapshot_id"] = json!(nested.snapshot_id);
            value["open_running"] = json!(nested.opening);
            value["workspace_status"] = json!(nested.status);
            value["workspace_error"] = json!(nested.error);
            value["selected_entry_name"] = json!(nested.selected_entry);
            value["inspector_tab"] = json!(nested.inspector_tab);
            value["visible_rows"] = json!(nested.visible_rows);
            value["nested"] = json!({
                "depth": nested.depth,
                "title": nested.title,
                "subtitle": nested.subtitle,
                "window_title": nested.window_title,
                "folder": nested.folder,
                "path": nested.path,
                "inside": nested.inside,
                "read_only": nested.read_only,
                "can_edit": nested.can_edit,
                "staged_inner": nested.staged_inner,
                "copied": nested.copied.map(|(copied, total)| json!({
                    "bytes": copied,
                    "total_bytes": total,
                })),
                "can_go_back": nested.can_go_back,
                "can_go_forward": nested.can_go_forward,
            });
        }
        ReadyScene::ListPreparation(preparation) => {
            value["archive_open"] = json!(false);
            value["opening_archive"] = json!(preparation.archive_name);
            value["open_running"] = json!(true);
            value["workspace_status"] = json!(preparation.status);
            value["list_preparation"] = json!({
                "prepared": preparation.prepared,
                "total": preparation.total,
                "first_visible_row": preparation.first_visible_row,
            });
        }
        ReadyScene::Add(add) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(add.archive_name);
            value["snapshot_id"] = json!(add.snapshot_id);
            value["source_metadata_revision"] = json!(add.source_metadata_revision);
            value["outline_rows"] = json!(add.rows);
            value["disk_input_staged"] = json!(add.staged);
            value["workspace_status"] = json!(add.status);
            if let Some(alert) = &add.alert {
                value["add_review"] = json!({
                    "question": alert.question,
                    "detail": alert.detail,
                    "details": alert.details,
                    "actions": alert.actions,
                    "default_button": alert.default_button,
                });
            }
        }
        ReadyScene::Recovery(recovery) => {
            value["archive_open"] = json!(recovery.archive_open);
            value["native_picker_pending"] = json!(false);
            value["archive_name"] = json!(recovery.file_name);
            value["recovery_alert"] = json!({
                "question": recovery.question,
                "detail": recovery.detail,
                "actions": recovery.actions,
                "details": recovery.details,
                "kind": recovery.kind,
                "dismiss": recovery.dismiss,
                "default_button": recovery.default_button,
            });
            value["recovery_written"] = json!(recovery.written);
            value["workspace_status"] = json!(recovery.status);
        }
        ReadyScene::TestFailure(failure) => {
            value["archive_open"] = json!(true);
            value["native_picker_pending"] = json!(false);
            value["archive_name"] = json!(failure.file_name);
            value["test_failure"] = json!({
                "question": failure.question,
                "detail": failure.detail,
                "actions": failure.actions,
                "details": failure.details,
                "kind": failure.kind,
                "dismiss": failure.dismiss,
            });
            value["workspace_status"] = json!(failure.status);
        }
        ReadyScene::MemoryAlert(alert) => {
            value["archive_open"] = json!(true);
            value["native_picker_pending"] = json!(false);
            value["archive_name"] = json!(alert.archive_name);
            value["snapshot_id"] = json!(alert.snapshot_id);
            // The key the Windows and Linux observers read the buttons from.
            value["memory_alert"] = json!({
                "question": alert.question,
                "detail": alert.detail,
                "actions": alert.actions,
                "kind": alert.kind,
                "dismiss": alert.dismiss,
            });
            value["workspace_status"] = json!(alert.status);
            value["workspace_error"] = json!(alert.error);
        }
        ReadyScene::MemoryExtraction {
            snapshot_id,
            agreed_memory,
            bytes_written,
            alert,
        } => {
            value["snapshot_id"] = json!(snapshot_id);
            value["agreed_memory_bytes"] = json!(agreed_memory);
            value["memory_extraction"] = json!({
                "bytes_written": bytes_written,
                "question": alert.question,
                "detail": alert.detail,
                "actions": alert.actions,
                "default_button": alert.default_button,
            });
        }
        ReadyScene::MemoryResult(result) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(result.archive_name);
            value["snapshot_id"] = json!(result.snapshot_id);
            value["entry_count"] = json!(result.entry_count);
            value["agreed_memory_bytes"] = json!(result.agreed_memory);
            value["verified_bytes"] = json!(result.verified_bytes);
            value["workspace_status"] = json!(result.status);
        }
        ReadyScene::ScannedInfo(info) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(info.snapshot_id);
            value["archive_name"] = json!(info.archive_name);
            value["provider"] = json!(info.provider);
            value["format"] = json!(info.format);
            value["entry_count"] = json!(info.entries);
            value["inspector_tab"] = json!(info.inspector_tab);
            value["inspector_visible"] = json!(info.inspector_visible);
            value["implementation"] = json!(info.implementation);
            value["unavailable_reasons"] = json!(info.reasons);
            value["document_dirty"] = json!(info.dirty);
            value["damage_warning"] = json!(info.damage_warning);
            value["workspace_status"] = json!(info.status);
            value["workspace_error"] = json!(info.error);
        }
        ReadyScene::Compound(view) => {
            value["snapshot_id"] = json!(view.snapshot_id);
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(view.archive_name);
            value["selected_entry_name"] = json!(view.selected_entry);
            value["selection_count"] = json!(view.selection_count);
            value["native_picker_pending"] = json!(view.picker_pending);
            value["document_dirty"] = json!(view.dirty);
            value["preview_image_size"] = json!(view.image_size);
            value["enclosing_entries"] = json!(view.enclosing_entries);
            value["selected_size"] = json!(view.selected_size);
            value["compound"] = json!({
                "format":view.format,
                "inspector_tab":view.inspector_tab,
                "preview":view.preview,
                "missing":view.missing,
            });
        }
        ReadyScene::SplitZip(info) => {
            value["snapshot_id"] = json!(info.snapshot_id);
            value["split_zip"] = json!({
                "format": info.format,
                "entries": info.entries,
                "rows": info.rows,
                "unavailable_reasons": info.reasons,
                "inspector_tab": info.inspector_tab,
            });
        }
        ReadyScene::AppleDoubleReview(alert) => {
            value["appledouble_review"] = json!({
                "question": alert.question,
                "detail": alert.detail,
                "details": alert.details,
                "actions": alert.actions,
                "default_button": alert.default_button,
            });
        }
        ReadyScene::AppleDoubleReport(report) => {
            value["appledouble_report"] = json!({
                "files_written": report.files_written,
                "modification_times_restored": report.modification_times_restored,
                "permissions_restored": report.permissions_restored,
                "members": report.members,
                "summary": report.summary,
                "question": report.alert.question,
                "detail": report.alert.detail,
                "actions": report.alert.actions,
                "default_button": report.alert.default_button,
            });
        }
        ReadyScene::MetadataView(view) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(view.archive_name);
            value["snapshot_id"] = json!(view.snapshot_id);
            value["selected_entry_name"] = json!(view.selected_entry);
            value["selection_count"] = json!(view.selection_count);
            value["document_dirty"] = json!(view.dirty);
            let text = |part: &Option<(String, bool)>| part.as_ref().map(|(text, _)| text.clone());
            let shown = |part: &Option<(String, bool)>| part.as_ref().map(|(_, shown)| *shown);
            value["macos_metadata_view"] = json!({
                "kind": view.kind,
                "member": view.member,
                "target": view.target,
                "content": view.content,
                "attributes": view.attributes,
                "finder_info_set": view.finder_info,
                "heading": text(&view.layout.heading),
                "heading_in_view": shown(&view.layout.heading),
                "summary": text(&view.layout.summary),
                "summary_in_view": shown(&view.layout.summary),
                "no_matching_item_in_view": view.layout.no_matching_item,
                "inspector_tab": view.inspector_tab,
                "inspector_tabs": view.inspector_tabs,
                "inspector_width": view.inspector_width,
            });
        }
        ReadyScene::NewNames(view) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(view.archive_name);
            value["snapshot_id"] = json!(view.snapshot_id);
            value["new_names"] = json!({
                "window_title": view.title,
                "row": view.row,
                "report": view.report,
                "folder": view.folder,
            });
        }
        ReadyScene::UnreadReport(report) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(report.archive_name);
            value["snapshot_id"] = json!(report.snapshot_id);
            value["workspace_status"] = json!(report.status);
            value["unread_report"] = json!({
                "files_written": report.files_written,
                "unread": report.unread,
                "question": report.alert.question,
                "detail": report.alert.detail,
                "actions": report.alert.actions,
                "kind": report.alert.kind,
                "default_button": report.alert.default_button,
            });
        }
        ReadyScene::ChangeAlert(change) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(change.archive_name);
            value["snapshot_id"] = json!(change.snapshot_id);
            value["change_alert"] = json!({
                "staged_deletion": change.staged_deletion,
                "question": change.alert.question,
                "detail": change.alert.detail,
                "actions": change.alert.actions,
                "kind": change.alert.kind,
                "default_button": change.alert.default_button,
            });
        }
        ReadyScene::MessageExport(report) => {
            value["archive_open"] = json!(true);
            value["archive_name"] = json!(report.archive_name);
            value["snapshot_id"] = json!(report.snapshot_id);
            value["workspace_status"] = json!(report.status);
            value["message_export"] = json!({
                "files_written": report.files_written,
                "question": report.alert.question,
                "detail": report.alert.detail,
                "actions": report.alert.actions,
                "kind": report.alert.kind,
                "default_button": report.alert.default_button,
            });
        }
        ReadyScene::OpenFailure(failure) => {
            value["archive_open"] = json!(failure.missing_data.is_some());
            if let Some(count) = failure.missing_data {
                value["files_without_data"] = json!(count);
            }
            value["native_picker_pending"] = json!(false);
            value["archive_name"] = json!(failure.file_name);
            value["open_failure"] = json!({
                "question": failure.question,
                "detail": failure.detail,
                "actions": failure.actions,
                "details": failure.details,
            });
            value["workspace_status"] = json!(failure.status);
            value["workspace_error"] = json!(failure.error);
        }
        ReadyScene::EditorUpdate { snapshot_id, alert } => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(snapshot_id);
            value["editor_update"] = json!({
                "question": alert.question,
                "detail": alert.detail,
                "actions": alert.actions,
                "kind": alert.kind,
                "default_button": alert.default_button,
            });
        }
        ReadyScene::EditorExtraction {
            snapshot_id,
            alert,
            report,
        } => {
            value["snapshot_id"] = json!(snapshot_id);
            value["editor_extraction"] = json!({
                "question": alert.question,
                "detail": alert.detail,
                "actions": alert.actions,
                "default_button": alert.default_button,
            });
            if let Some(report) = report {
                value["editor_extraction"]["files_written"] = json!(report.files_written);
                value["editor_extraction"]["directories_created"] =
                    json!(report.directories_created);
                value["editor_extraction"]["modification_times_restored"] =
                    json!(report.modification_times_restored);
                value["editor_extraction"]["permissions_restored"] =
                    json!(report.permissions_restored);
            }
        }
        ReadyScene::TemporaryAlert(alert) => {
            value["archive_open"] = json!(true);
            value["native_picker_pending"] = json!(false);
            value["archive_name"] = json!(alert.archive_name);
            value["temporary_alert"] = json!({
                "file_name": alert.file_name,
                "question": alert.question,
                "detail": alert.detail,
                "actions": alert.actions,
                "kind": alert.kind,
                "destructive": alert.destructive,
                "copies": alert.copies,
                "quitting": alert.quitting,
                "held_copies": alert.held_copies,
                "unchanged_copy_removed": alert.unchanged_copy_removed,
                "abandoned_session": alert.abandoned_session,
            });
            value["workspace_status"] = json!(alert.status);
            value["workspace_error"] = json!(alert.error);
        }
        ReadyScene::UnlockPrompt(prompt) => {
            value["archive_open"] = json!(false);
            value["native_picker_pending"] = json!(false);
            value["archive_name"] = json!(prompt.file_name);
            value["password_prompt"] = json!({
                "heading": prompt.heading,
                "detail": prompt.detail,
                "retry": prompt.retry,
                "field": prompt.field,
                "confirm": prompt.confirm,
                "buttons": prompt.buttons,
            });
            value["workspace_status"] = json!(prompt.status);
            value["workspace_error"] = json!(prompt.error);
        }
        ReadyScene::Rename(rename) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(rename.snapshot_id);
            value["selected_entry_id"] = json!(rename.entry_id);
            value["selected_entry_name"] = json!(rename.entry_name);
            value["rename_editor_text"] = json!(rename.editor_text);
            value["pending_renames"] = json!(rename.pending_renames);
        }
        ReadyScene::Encoding(encoding) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(encoding.snapshot_id);
            value["metadata_revision"] = json!(encoding.metadata_revision);
            value["selected_entry_id"] = json!(encoding.entry_id);
            value["selected_entry_name"] = json!(encoding.entry_name);
            value["raw_name_hex"] = json!(encoding.raw_name_hex);
            value["filename_encoding"] = json!(encoding.encoding);
            value["filename_encoding_label"] = json!(encoding.encoding_label);
            value["preview_crc32_verified"] = json!(true);
            value["preview_bytes"] = json!(encoding.preview_bytes);
        }
        ReadyScene::Editing(edit) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(edit.snapshot_id);
            value["source_metadata_revision"] = json!(edit.source_metadata_revision);
            value["archive_name"] = json!(edit.archive_name);
            value["visible_entry_count"] = json!(edit.visible_entry_count);
            value["pending_deletions"] = json!(edit.pending_deletions);
            value["pending_renames"] = json!(edit.pending_renames);
            value["discard_prompt"] = json!(edit.discard_prompt);
            value["native_picker_pending"] = json!(edit.picker_pending);
            value["workspace_error"] = json!(edit.error);
            value["workspace_status"] = json!(edit.status);
            value["source_changed"] = json!(edit.source_changed);
        }
        ReadyScene::Filename(filename) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(filename.snapshot_id);
            value["metadata_revision"] = json!(filename.metadata_revision);
            value["selected_entry_id"] = json!(filename.entry_id);
            value["selected_entry_name"] = json!(filename.entry_name);
            value["filename_state"] = json!(filename.name_state);
            value["filename_candidate_count"] = json!(filename.candidate_count);
            value["filename_selected_candidate"] = json!(filename.selected_candidate);
            value["filename_control_visible"] = json!(filename.control_visible);
            value["pending_deletions"] = json!(0);
            value["pending_renames"] = json!(0);
        }
        ReadyScene::FilenameWorkflow(workflow) => {
            value["archive_open"] = json!(true);
            value["snapshot_id"] = json!(workflow.snapshot_id);
            value["metadata_revision"] = json!(workflow.metadata_revision);
            value["filename_paths"] = json!(workflow.paths);
            value["filename_proposed_paths"] = json!(workflow.proposed_paths);
            value["filename_selected_ids"] = json!(workflow.selected_ids);
            value["filename_selected_folders"] = json!(workflow.selected_folders);
            value["filename_review_open"] = json!(workflow.review_open);
            value["filename_can_apply"] = json!(workflow.can_apply);
            value["filename_can_place"] = json!(workflow.can_place);
            value["filename_collision_count"] = json!(workflow.collisions);
            value["filename_remembered"] = json!(workflow.remembered);
            value["pending_conversions"] = json!(workflow.pending_conversions);
            value["document_dirty"] = json!(workflow.dirty);
            value["conversion_undo_redo_verified"] = json!(workflow.undo_redo_verified);
            value["conversion_undo_redo_input"] = if workflow.undo_redo_verified {
                json!(if cfg!(target_os = "macos") {
                    "AppKit Edit menu"
                } else {
                    "workspace keyboard"
                })
            } else {
                json!(null)
            };
            value["native_picker_pending"] = json!(workflow.picker_pending);
            value["native_picker_title"] = json!(workflow.picker_title);
        }
        #[cfg(target_os = "macos")]
        ReadyScene::OpenPanelRequested => {
            value["archive_open"] = json!(false);
            value["native_picker_pending"] = json!(true);
        }
    }
    value
}

/// The File tab's layout, or null where the inspector has no tabs.
fn inspector_layout(layout: Option<InspectorLayout>) -> Value {
    layout.map_or(Value::Null, |layout| {
        json!({
            "available_height": layout.available_height,
            "preview_height": layout.preview_height,
            "preview_floor": layout.preview_floor,
            "property_row_height": layout.property_row_height,
            "property_rows": layout.property_rows,
            "disclosure_in_view": layout.disclosure_in_view,
        })
    })
}

fn save_shot(directory: &Path, mut shot: Shot) -> Result<(), String> {
    if let Some(image) = &shot.image {
        let dimensions = write_client_image(directory, shot.scene, image)?;
        shot.metadata["pixel_dimensions"] = json!(dimensions);
    } else if shot.metadata["capture_kind"] != "native-panel-request"
        && shot.metadata["capture_kind"] != "native-alert-request"
    {
        return Err("a client capture requires renderer pixels".into());
    }
    let metadata_path = directory.join(format!("{}.json", shot.scene.name()));
    let mut metadata = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(metadata_path)
        .map_err(|error| format!("create capture metadata: {error}"))?;
    serde_json::to_writer_pretty(&mut metadata, &shot.metadata)
        .map_err(|error| format!("write capture metadata: {error}"))?;
    metadata
        .flush()
        .map_err(|error| format!("flush capture metadata: {error}"))?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join(format!("{}.ready", shot.scene.name())))
        .map_err(|error| format!("publish capture readiness: {error}"))?;

    // Only the writer waits; the actual window or native sheet remains live.
    let acknowledgement = directory.join(format!("{}.continue", shot.scene.name()));
    let started = Instant::now();
    loop {
        if acknowledgement
            .try_exists()
            .map_err(|error| error.to_string())?
        {
            return Ok(());
        }
        if started.elapsed() > ACK_DEADLINE {
            return Err("capture driver did not acknowledge the scene within 45 seconds".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn write_client_image(
    directory: &Path,
    scene: Scene,
    image: &egui::ColorImage,
) -> Result<[usize; 2], String> {
    let [width, height] = image.resolution();
    let count = width
        .checked_mul(height)
        .ok_or("capture dimensions overflow")?;
    if width < 320 || height < 240 || count > MAX_PIXELS || image.pixels().len() != count {
        return Err("capture has invalid or excessive pixel dimensions".into());
    }
    if image
        .pixels()
        .iter()
        .all(|pixel| *pixel == image.pixels()[0])
    {
        return Err("renderer returned a uniform image, not the prepared workspace".into());
    }
    // egui stores premultiplied colors; PNG requires straight alpha. This is an
    // encoding conversion, preserving the renderer's colors and transparency.
    let bytes: Vec<_> = image
        .pixels()
        .iter()
        .flat_map(egui::Color32::to_srgba_unmultiplied)
        .collect();
    let path = directory.join(format!("{}.png", scene.name()));
    write_png(&path, width as u32, height as u32, &bytes)?;
    Ok([width, height])
}

pub(crate) fn write_png(path: &Path, width: u32, height: u32, bytes: &[u8]) -> Result<(), String> {
    let file: File = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("create native PNG: {error}"))?;
    let mut writer = BufWriter::new(file);
    image::codecs::png::PngEncoder::new(&mut writer)
        .write_image(bytes, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|error| format!("encode native PNG: {error}"))?;
    writer
        .flush()
        .map_err(|error| format!("flush native PNG: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_review_records_the_cancel_default_and_open_source() {
        use arcforge_ui_egui::native_capture::ReadyInputAlert;
        let ready = ReadyScene::ConversionReview {
            snapshot_id: "conversion-source".into(),
            alert: ReadyInputAlert {
                question: "Convert this archive?".into(),
                detail: "Omit archive and entry comments.".into(),
                details: None,
                actions: vec!["Convert".into(), "Review Entries…".into()],
                kind: "warning",
                default_button: "Cancel".into(),
            },
        };
        let context = egui::Context::default();
        let value = scene_metadata(Scene::ConversionReview, &ready, &context, None);
        assert_eq!(value["archive_name"], "workspace-demo.zip");
        assert_eq!(value["snapshot_id"], "conversion-source");
        assert_eq!(value["conversion_review"]["default_button"], "Cancel");
        assert_eq!(value["conversion_review"]["actions"][0], "Convert");
    }

    #[test]
    fn the_scenes_of_1055_and_1057_record_what_the_windows_say() {
        use arcforge_ui_egui::native_capture::{ReadyFormats, ReadyInputAlert, ReadyOpenChoice};
        let context = egui::Context::default();
        let ready = ReadyScene::Formats(ReadyFormats {
            title: "Settings".into(),
            search: "image".into(),
            sorted_by: "Format".into(),
            descending: true,
            formats: vec![
                vec!["UDF image".into(), ".udf".into()],
                vec!["ISO 9660 image".into(), ".iso".into()],
            ],
        });
        let value = scene_metadata(Scene::SortedFormats, &ready, &context, None);
        assert_eq!(value["format_list"]["search"], "image");
        assert_eq!(value["format_list"]["descending"], true);
        assert_eq!(
            value["format_list"]["formats"],
            json!([["UDF image", ".udf"], ["ISO 9660 image", ".iso"]])
        );

        let ready = ReadyScene::OpenChoice(ReadyOpenChoice {
            snapshot_id: "backup".into(),
            entry: "Weather.xapk",
            stand_in: "App Player",
            alert: ReadyInputAlert {
                question: "How do you want to open “Weather.xapk”?".into(),
                detail: "This file is an archive.".into(),
                details: None,
                actions: vec!["Open as Archive".into(), "Open in App Player".into()],
                kind: "question",
                default_button: "Open as Archive".into(),
            },
        });
        let value = scene_metadata(Scene::OpenChoice, &ready, &context, None);
        assert_eq!(value["snapshot_id"], "backup");
        assert_eq!(value["open_choice"]["entry"], "Weather.xapk");
        assert_eq!(value["open_choice"]["stand_in_app"], "App Player");
        assert_eq!(value["open_choice"]["default_button"], "Open as Archive");
        assert_eq!(value["open_choice"]["actions"][1], "Open in App Player");
    }

    #[test]
    fn the_scenes_of_1108_record_the_setting_and_the_question() {
        use arcforge_ui_egui::native_capture::{ReadyInputAlert, ReadyMetadataSetting};
        let context = egui::Context::default();
        let ready = ReadyScene::MetadataSetting(ReadyMetadataSetting {
            title: "Settings".into(),
            page: "Extracting".into(),
            label: "macOS metadata in archives".into(),
            options: vec!["Ask".into(), "Leave Out".into()],
            selected: "Ask".into(),
        });
        let value = scene_metadata(Scene::MacMetadataSetting, &ready, &context, None);
        assert_eq!(value["scene"], "170-macos-metadata-setting");
        assert_eq!(value["metadata_setting"]["window_title"], "Settings");
        assert_eq!(value["metadata_setting"]["selected"], "Ask");

        let ready = ReadyScene::MetadataQuestion {
            snapshot_id: "finder".into(),
            alert: ReadyInputAlert {
                question: "This archive has 5 files with macOS metadata.".into(),
                detail: "These ._ files hold Finder tags.".into(),
                details: None,
                actions: vec!["Leave Out".into(), "Keep as ._ Files".into()],
                kind: "question",
                default_button: "Leave Out".into(),
            },
        };
        let value = scene_metadata(Scene::MacMetadataQuestion, &ready, &context, None);
        assert_eq!(value["scene"], "171-macos-metadata-question");
        assert_eq!(value["snapshot_id"], "finder");
        assert_eq!(value["metadata_question"]["default_button"], "Leave Out");
        assert_eq!(value["metadata_question"]["actions"][1], "Keep as ._ Files");
    }

    #[test]
    fn the_damaged_previews_record_the_note_and_the_place_of_each_page() {
        use arcforge_ui_egui::native_capture::ReadyDamagedPreview;
        let context = egui::Context::default();
        let picture = ReadyDamagedPreview {
            snapshot_id: "ferry".into(),
            archive_name: "Ferry trip.zip".into(),
            selected_entry: "Harbor.jpg".into(),
            image_size: Some([480, 320]),
            note: Some("The file ends too early: 104 rows are missing.".into()),
            page_count: None,
            pages: Vec::new(),
        };
        let document = ReadyDamagedPreview {
            selected_entry: "Boarding passes.pdf".into(),
            image_size: None,
            note: None,
            page_count: Some(3),
            pages: vec![None, Some("This page cannot be shown.".into()), None],
            ..picture.clone()
        };
        let ready = ReadyScene::DamagedPreview(picture);
        let value = scene_metadata(Scene::DamagedPicture, &ready, &context, None);
        assert_eq!(value["scene"], "188-damaged-picture");
        assert_eq!(value["selected_entry_name"], "Harbor.jpg");
        assert_eq!(value["preview_image_size"], json!([480, 320]));
        assert_eq!(
            value["damaged_preview"]["note"],
            "The file ends too early: 104 rows are missing."
        );
        let ready = ReadyScene::DamagedPreview(document);
        let value = scene_metadata(Scene::DamagedPdf, &ready, &context, None);
        assert_eq!(value["scene"], "189-damaged-pdf");
        assert_eq!(value["damaged_preview"]["page_count"], 3);
        assert_eq!(
            value["damaged_preview"]["pages"],
            json!([null, "This page cannot be shown.", null])
        );
    }

    #[test]
    fn editor_staging_records_the_source_revision_and_revalidated_snapshot() {
        use arcforge_ui_egui::native_capture::{ReadyAdd, ReadyEdit};

        let add = ReadyScene::Add(ReadyAdd {
            archive_name: "workspace-editor-source.zip".into(),
            snapshot_id: "revalidated".into(),
            source_metadata_revision: "original".into(),
            rows: Vec::new(),
            alert: None,
            status: String::new(),
            staged: false,
        });
        let edits = ReadyScene::Editing(ReadyEdit {
            snapshot_id: "revalidated".into(),
            source_metadata_revision: "original".into(),
            archive_name: "workspace-editor-source.zip".into(),
            visible_entry_count: 3,
            pending_deletions: 1,
            pending_renames: 1,
            discard_prompt: false,
            picker_pending: false,
            error: None,
            status: String::new(),
            source_changed: false,
        });
        let context = egui::Context::default();
        for (scene, ready) in [(Scene::EditorAddReview, add), (Scene::EditorEdits, edits)] {
            let recorded = scene_metadata(scene, &ready, &context, None);
            assert_eq!(recorded["snapshot_id"], "revalidated");
            assert_eq!(recorded["source_metadata_revision"], "original");
        }
    }

    #[test]
    fn mac_metadata_alert_serializes_the_open_snapshot() {
        use arcforge_ui_egui::native_capture::ReadyInputAlert;

        let context = egui::Context::default();
        let ready = ReadyScene::MacMetadata {
            snapshot_id: "open-tar-snapshot".into(),
            alert: ReadyInputAlert {
                question: "macOS Metadata in Archives".into(),
                detail: String::new(),
                details: None,
                actions: vec!["Leave Out".into(), "Keep as ._ Files".into()],
                kind: "question",
                default_button: "Leave Out".into(),
            },
        };
        let metadata = scene_metadata(Scene::MacMetadata, &ready, &context, None);
        let encoded = serde_json::to_vec(&metadata).unwrap();
        let recorded: Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(recorded["snapshot_id"], "open-tar-snapshot");
        assert_eq!(recorded["archive_name"], "Field Notes.tar.gz");
    }

    #[test]
    fn the_memory_alert_records_its_question_and_buttons_for_the_observers() {
        use arcforge_ui_egui::native_capture::ReadyMemoryAlert;

        let ready = ReadyScene::MemoryAlert(ReadyMemoryAlert {
            archive_name: "Long Window.zst".into(),
            snapshot_id: "snapshot".into(),
            question: "Allow ArcForge to use 514 MiB of memory?".into(),
            detail: "Decoding this archive needs 514 MiB of memory.".into(),
            actions: vec!["Continue".into()],
            kind: "warning",
            dismiss: "Cancel",
            status: "“Long Window.zst” could not be tested.".into(),
            error: Some("decoding needs 514 MiB of memory".into()),
        });
        let metadata = scene_metadata(Scene::MemoryAlert, &ready, &egui::Context::default(), None);
        let encoded = serde_json::to_vec(&metadata).unwrap();
        let recorded: Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(recorded["scene"], "108-memory-alert");
        assert_eq!(recorded["archive_open"], true);
        assert_eq!(recorded["archive_name"], "Long Window.zst");
        assert_eq!(recorded["memory_alert"]["actions"], json!(["Continue"]));
        assert_eq!(
            recorded["memory_alert"]["question"],
            "Allow ArcForge to use 514 MiB of memory?"
        );
        assert_eq!(recorded["memory_alert"]["dismiss"], "Cancel");
        assert_eq!(
            recorded["workspace_error"],
            "decoding needs 514 MiB of memory"
        );
    }

    #[test]
    fn list_preparation_serializes_a_running_open_without_a_document() {
        use arcforge_ui_egui::native_capture::ReadyPreparation;

        let ready = ReadyScene::ListPreparation(ReadyPreparation {
            archive_name: "Large listing.zip".into(),
            status: "Preparing the list… 1024 of 40000 entries (2%)".into(),
            prepared: 1024,
            total: 40_000,
            first_visible_row: "d0000/f0000000.txt".into(),
        });
        let metadata = scene_metadata(
            Scene::ListPreparation,
            &ready,
            &egui::Context::default(),
            None,
        );
        let encoded = serde_json::to_vec(&metadata).unwrap();
        let recorded: Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(recorded["scene"], "106-list-preparation");
        assert_eq!(recorded["archive_open"], false);
        assert!(recorded["snapshot_id"].is_null());
        assert_eq!(recorded["open_running"], true);
        assert_eq!(recorded["opening_archive"], "Large listing.zip");
        assert_eq!(
            recorded["list_preparation"],
            json!({"prepared":1024, "total":40000, "first_visible_row":"d0000/f0000000.txt"})
        );
        assert_eq!(
            recorded["workspace_status"],
            "Preparing the list… 1024 of 40000 entries (2%)"
        );
    }

    #[test]
    fn a_nested_level_records_its_chain_path_and_reason() {
        use arcforge_ui_egui::native_capture::ReadyNested;

        let ready = ReadyScene::Nested(ReadyNested {
            file_name: "Project files.zip".into(),
            snapshot_id: "child".into(),
            depth: 1,
            title: "Field Notes 1.0.zip".into(),
            subtitle: "in Project files.zip › Releases".into(),
            window_title: "Field Notes 1.0.zip — Project files.zip — ArcForge".into(),
            folder: Some("Notes/".into()),
            path: vec![
                "Project files.zip".into(),
                "Releases".into(),
                "Field Notes 1.0.zip".into(),
                "Notes".into(),
            ],
            selected_entry: None,
            inside: Some("Project files.zip › Releases/Field Notes 1.0.zip".into()),
            read_only: Some("This archive is inside another.".into()),
            can_edit: false,
            staged_inner: false,
            status: "Opened Field Notes 1.0.zip · Read-only".into(),
            opening: false,
            copied: None,
            can_go_back: true,
            can_go_forward: false,
            inspector_tab: 1,
            visible_rows: vec!["Notes/Readings.csv".into()],
            error: None,
        });
        let metadata = scene_metadata(
            Scene::NestedArchive,
            &ready,
            &egui::Context::default(),
            None,
        );
        let encoded = serde_json::to_vec(&metadata).unwrap();
        let recorded: Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(recorded["scene"], "116-nested-archive");
        assert_eq!(recorded["archive_open"], true);
        assert_eq!(recorded["archive_name"], "Project files.zip");
        assert_eq!(recorded["snapshot_id"], "child");
        assert_eq!(recorded["open_running"], false);
        assert!(recorded["workspace_error"].is_null());
        assert!(recorded["selected_entry_name"].is_null());
        assert_eq!(recorded["inspector_tab"], 1);
        let nested = &recorded["nested"];
        assert_eq!(nested["depth"], 1);
        assert_eq!(nested["can_edit"], false);
        assert_eq!(nested["subtitle"], "in Project files.zip › Releases");
        assert_eq!(nested["folder"], "Notes/");
        assert_eq!(nested["path"][2], "Field Notes 1.0.zip");
        assert!(nested["copied"].is_null());
        assert_eq!(nested["can_go_back"], true);
    }

    #[test]
    fn compound_scene_records_which_cabinet_is_missing_without_a_picker() {
        let ready = ReadyScene::Compound(arcforge_ui_egui::native_capture::ReadyCompound {
            snapshot_id: "installer".into(),
            archive_name: "Separate media.msi".into(),
            selected_entry: "Files/Field Notes/Docs/Guide.txt".into(),
            selection_count: 1,
            inspector_tab: 0,
            format: "msi".into(),
            missing: Some("notes.cab".into()),
            selected_size: None,
            enclosing_entries: vec![],
            preview: None,
            image_size: None,
            picker_pending: false,
            dirty: false,
        });
        let value = scene_metadata(
            Scene::InstallerMedia,
            &ready,
            &egui::Context::default(),
            None,
        );
        assert_eq!(value["scene"], "134-installer-media");
        assert_eq!(value["snapshot_id"], "installer");
        assert_eq!(value["archive_name"], "Separate media.msi");
        assert_eq!(
            value["selected_entry_name"],
            "Files/Field Notes/Docs/Guide.txt"
        );
        assert_eq!(value["native_picker_pending"], false);
        assert_eq!(
            value["compound"],
            json!({"format":"msi","inspector_tab":0,"missing":"notes.cab","preview":null})
        );
    }

    #[test]
    fn metadata_view_records_what_the_section_shows_and_where() {
        use arcforge_ui_egui::native_capture::{MetadataLayout, ReadyMetadataView};

        let context = egui::Context::default();
        let ready = ReadyScene::MetadataView(ReadyMetadataView {
            archive_name: "Notes from Finder.zip".into(),
            snapshot_id: "finder-zip".into(),
            selected_entry: "__MACOSX/Notes/._lonely.txt".into(),
            selection_count: 1,
            kind: "AppleDouble file".into(),
            member: "__MACOSX/Notes/._lonely.txt".into(),
            target: "missing",
            content: "metadata",
            attributes: vec!["com.apple.provenance".into(), "com.example.note".into()],
            finder_info: Some(true),
            layout: MetadataLayout {
                heading: Some(("Metadata for “lonely.txt”".into(), true)),
                summary: Some(("Finder info · 2 attributes".into(), false)),
                no_matching_item: Some(true),
            },
            inspector_tab: 0,
            inspector_tabs: true,
            inspector_width: 422,
            dirty: false,
        });
        let metadata = scene_metadata(Scene::AppleDoubleOrphan, &ready, &context, None);
        let view = &metadata["macos_metadata_view"];
        assert_eq!(metadata["scene"], "104-appledouble-orphan");
        assert_eq!(
            metadata["selected_entry_name"],
            "__MACOSX/Notes/._lonely.txt"
        );
        assert_eq!(view["target"], "missing");
        assert_eq!(view["heading"], "Metadata for “lonely.txt”");
        assert_eq!(view["heading_in_view"], true);
        assert_eq!(view["summary_in_view"], false);
        assert_eq!(view["no_matching_item_in_view"], true);
        assert_eq!(view["finder_info_set"], true);
    }

    #[test]
    fn native_capture_allows_slow_progress_but_bounds_a_stalled_scene() {
        // The slow Intel run acknowledged 108 scenes before the old
        // watchdog expired, with only four seconds between recent frames.
        assert_eq!(
            capture_timeout(Duration::from_secs(435), Duration::from_secs(4)),
            None
        );
        assert_eq!(
            capture_timeout(Duration::from_secs(190), SCENE_DEADLINE),
            Some(("scene", SCENE_DEADLINE))
        );
        assert_eq!(
            capture_timeout(SESSION_DEADLINE, Duration::from_secs(4)),
            Some(("session", SESSION_DEADLINE))
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_history_waits_for_document_focus_after_the_review_sheet() {
        for redo in [false, true] {
            let context = egui::Context::default();
            let shell = NativeShell::default();
            let outcome = Outcome::default();
            let mut session = Session::new(
                PathBuf::from("unused-native-history-focus/shots"),
                context.clone(),
                outcome.clone(),
                std::rc::Rc::default(),
            )
            .unwrap();
            session.native_history_shortcut = Some(redo);
            for (focused, should_raise) in [(false, true), (false, false), (true, false)] {
                let mut input = egui::RawInput::default();
                input
                    .viewports
                    .entry(egui::ViewportId::ROOT)
                    .or_default()
                    .focused = Some(focused);
                let mut output = context.run_ui(input, |ui| {
                    session.service_native_capture_input(&shell, ui.ctx());
                });
                output.textures_delta.clear();
                assert_eq!(session.native_history_shortcut, (!focused).then_some(redo));
                let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
                assert_eq!(
                    commands.contains(&egui::ViewportCommand::Focus),
                    should_raise
                );
                if !focused {
                    assert!(outcome.lock().unwrap().is_none());
                }
            }
            // After focus returns the native action is mandatory. A missing
            // AppKit shell must still fail the capture.
            assert_eq!(
                *outcome.lock().unwrap(),
                Some(Err("native shell is unavailable".into()))
            );
        }
    }

    #[test]
    fn native_history_shortcuts_do_not_enter_the_workspace_input_queue() {
        let context = egui::Context::default();
        let mut session = Session::new(
            PathBuf::from("unused-native-history-capture/shots"),
            context,
            Outcome::default(),
            std::rc::Rc::default(),
        )
        .unwrap();
        for redo in [false, true] {
            let modifiers = if redo {
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT
            } else {
                egui::Modifiers::COMMAND
            };
            session.queue_key(egui::Key::Z, modifiers, true);
            let mut input = egui::RawInput::default();
            session.feed_input(&mut input);
            assert!(
                input.events.is_empty(),
                "AppKit must receive its native menu action"
            );
            assert_eq!(session.native_history_shortcut.take(), Some(redo));

            session.queue_key(egui::Key::Z, modifiers, false);
            for pressed in [true, false] {
                let mut input = egui::RawInput::default();
                session.feed_input(&mut input);
                assert!(matches!(
                    input.events.as_slice(),
                    [egui::Event::Key { key: egui::Key::Z, pressed: actual, .. }]
                        if *actual == pressed
                ));
            }
        }
        // Review Apply and Escape remain real workspace key events even when
        // the host has attached a native menu.
        for (key, modifiers) in [
            (egui::Key::Enter, egui::Modifiers::COMMAND),
            (egui::Key::Escape, egui::Modifiers::NONE),
        ] {
            session.queue_key(key, modifiers, true);
            assert!(session.native_history_shortcut.is_none());
            for pressed in [true, false] {
                let mut input = egui::RawInput::default();
                session.feed_input(&mut input);
                assert!(matches!(
                    input.events.as_slice(),
                    [egui::Event::Key { key: actual_key, pressed: actual_pressed, .. }]
                        if *actual_key == key && *actual_pressed == pressed
                ));
            }
        }
    }

    /// When the last scene is an alert that the observer closes from
    /// outside, as scene 84 was on Windows and Linux before the TAR scenes,
    /// the run must not end before the workspace has handled that answer
    /// and undone what the capture did for the scene.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_run_ends_only_after_the_workspace_has_handled_the_last_alert() {
        let directory = std::env::temp_dir().join(format!(
            "arcforge-capture-closing-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(directory.join("client")).unwrap();
        let context = egui::Context::default();
        let mut workspace = arcforge_ui_egui::ArchiveWorkspace::new(None);
        let outcome = Outcome::default();
        let mut session = Session::new(
            directory.join("client"),
            context.clone(),
            outcome.clone(),
            std::rc::Rc::default(),
        )
        .unwrap();
        session.scene_index = Scene::ALL.len() - 1;
        session.phase = Phase::Saving;
        session.alert_window_id = Some(7);
        session.event_sender.send(Event::Saved).unwrap();
        let shell = NativeShell::default();
        session.after_frame(&mut workspace, &context, &shell);
        assert!(matches!(session.phase, Phase::Closing));
        assert!(outcome.lock().unwrap().is_none());
        assert_eq!(session.take_alert_to_cancel().map(|(id, _)| id), Some(7));
        // Nothing is left to undo, so the next frame ends the run.
        session.after_frame(&mut workspace, &context, &shell);
        assert!(session.finished());
        assert_eq!(*outcome.lock().unwrap(), Some(Ok(())));
        drop(session);
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn filename_selection_uses_settled_control_geometry_after_scrolling() {
        for size in [egui::vec2(1280.0, 800.0), egui::vec2(1024.0, 768.0)] {
            assert_filename_selection_after_scroll(size);
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn assert_filename_selection_after_scroll(size: egui::Vec2) {
        // Exercise the real Session input queue and real workspace at the failed
        // Linux/Windows viewports. Renderer acknowledgements are simulated; this is
        // an interaction regression, not native screenshot evidence.
        let directory = std::env::temp_dir().join(format!(
            "arcforge-capture-name-input-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&directory).unwrap();
        let hexadecimal: String = include_str!("../../../tests/fixtures/zip-name-evidence.hex")
            .split_whitespace()
            .collect();
        let bytes: Vec<_> = (0..hexadecimal.len())
            .step_by(2)
            .map(|offset| u8::from_str_radix(&hexadecimal[offset..offset + 2], 16).unwrap())
            .collect();
        let fixture = directory.join("filename-evidence.zip");
        fs::write(&fixture, &bytes).unwrap();
        let context = egui::Context::default();
        let mut workspace = arcforge_ui_egui::ArchiveWorkspace::new(Some(fixture.clone()));
        workspace.capture_filename_preferences(
            directory
                .join("preferences")
                .join("filename-decisions.json"),
        );
        let outcome = Outcome::default();
        let mut session = Session::new(
            directory.join("client"),
            context.clone(),
            outcome.clone(),
            std::rc::Rc::default(),
        )
        .unwrap();
        session.scene_index = Scene::ALL
            .iter()
            .position(|scene| *scene == Scene::FilenameConflict)
            .unwrap();
        let shell = NativeShell::default();
        let mut scrolled = false;
        let mut resolved = false;
        let mut readiness_settled = true;
        let mut review_seen = false;
        let mut proposal_seen = false;
        let mut review_geometry = (None, None);
        let mut apply_keys = Vec::new();
        let mut buttons = Vec::new();
        for frame in 0..1200 {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                time: Some(f64::from(frame) / 60.0),
                ..Default::default()
            };
            session.feed_input(&mut input);
            scrolled |= input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::MouseWheel { .. }));
            let button = input.events.iter().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    ..
                } => Some((*pos, *pressed)),
                _ => None,
            });
            let candidate_before_input = workspace.capture_filename_control();
            let disclosure_before_input = workspace.capture_filename_disclosure();
            for event in &input.events {
                if let egui::Event::Key {
                    key: egui::Key::Enter,
                    pressed,
                    modifiers,
                    ..
                } = event
                {
                    assert!(modifiers.command, "the review requires explicit Apply");
                    assert!(
                        review_seen && proposal_seen,
                        "Apply must follow a visible review of the proposed full path: size={size:?}, frame={frame}, review={review_seen}, proposal={proposal_seen}, geometry={review_geometry:?}"
                    );
                    apply_keys.push(*pressed);
                }
            }
            let mut output = context.run_ui(input, |ui| {
                workspace.enable_filesystem_favorites(ui.ctx());
                workspace.show(ui);
                session.after_frame(&mut workspace, ui.ctx(), &shell);
            });
            review_geometry = (
                text_geometry(&output, "Filename encoding"),
                text_geometry(&output, "Proposed: Local name.txt"),
            );
            review_seen |= review_geometry
                .0
                .is_some_and(|(rect, clip)| clip.contains_rect(rect));
            proposal_seen |= review_geometry
                .1
                .is_some_and(|(rect, clip)| clip.contains_rect(rect));
            output.textures_delta.clear();
            let scrolling = context.input(|input| input.is_scrolling());
            if let Some((pos, pressed)) = button {
                buttons.push((
                    pressed,
                    pos,
                    candidate_before_input,
                    workspace.capture_filename_control(),
                    scrolling,
                    disclosure_before_input,
                ));
            }
            if matches!(session.phase, Phase::AwaitingPaint(_) | Phase::Saving) {
                readiness_settled &= session.pending_input.is_empty() && !scrolling;
            }
            if let Phase::AwaitingPaint(ReadyScene::Filename(ready)) = &session.phase {
                if Scene::ALL[session.scene_index] == Scene::FilenameSelected {
                    assert_eq!(apply_keys, [true, false]);
                    assert_eq!(ready.selected_candidate.as_deref(), Some("local-unicode:0"));
                    assert_eq!(ready.entry_name, "Local name.txt");
                    assert!(ready.control_visible);
                    resolved = true;
                    break;
                }
                session.event_sender.send(Event::Painted).unwrap();
            } else if matches!(session.phase, Phase::Saving) {
                session.event_sender.send(Event::Saved).unwrap();
            } else if session.finished() {
                break;
            } else {
                // Opening the archive and keeping the choice are work of
                // another thread, which needs real time.
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        drop(session);
        drop(workspace);
        drop(context);
        assert_eq!(fs::read(&fixture).unwrap(), bytes);
        fs::remove_dir_all(directory).unwrap();
        assert!(
            scrolled,
            "the regression must exercise the short inspector's scroll path"
        );
        assert!(
            readiness_settled,
            "{size:?}: screenshot readiness must wait for queued input and scrolling"
        );
        assert!(
            resolved,
            "{size:?}: selection did not resolve after scrolling; outcome={:?}, buttons={buttons:?}",
            outcome.lock().unwrap()
        );
        assert_eq!(
            buttons.iter().map(|button| button.0).collect::<Vec<_>>(),
            [true, false, true, false]
        );
        assert!(review_seen && proposal_seen);
        assert_eq!(apply_keys, [true, false]);
        for (pressed, pos, before, _, scrolling, disclosure) in buttons.iter().copied().take(2) {
            let (control, clip) = disclosure.expect("first open the collapsed metadata section");
            assert!(
                before.is_none()
                    && !scrolling
                    && clip.contains_rect(control)
                    && control.contains(pos),
                "{size:?}: metadata disclosure {pressed} at {pos:?}, live={control:?}, clip={clip:?}"
            );
        }
        for (pressed, pos, before, after, scrolling, _) in buttons.into_iter().skip(2) {
            let (control, clip) =
                before.expect("the candidate must be visible before each click event");
            assert!(
                !scrolling && clip.contains_rect(control) && control.contains(pos),
                "{size:?}: pressed={pressed} at {pos:?}, live={control:?}, clip={clip:?}, scrolling={scrolling}"
            );
            if pressed {
                assert_eq!(
                    after, before,
                    "press must retain the settled inspector control"
                );
            } else {
                assert!(
                    after.is_none(),
                    "release must enter transactional review before Apply"
                );
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn text_geometry(
        output: &egui::FullOutput,
        expected: &str,
    ) -> Option<(egui::Rect, egui::Rect)> {
        fn find(shape: &egui::epaint::Shape, expected: &str) -> Option<egui::Rect> {
            match shape {
                egui::epaint::Shape::Text(text) if text.galley.job.text == expected => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()))
                }
                egui::epaint::Shape::Vec(shapes) => {
                    shapes.iter().find_map(|shape| find(shape, expected))
                }
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, expected).map(|rect| (rect, shape.clip_rect)))
    }

    // macOS requires the AppKit shell, which a test has no window for.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn scene_01_opens_the_archive_from_the_fresh_start_window() {
        // A real Session and workspace without a renderer: the fresh start
        // must be ready with nothing open, and scene 01 must then open the
        // file beside the scene folder. This ZIP lacks Guide.txt, so scene 01
        // stops with that error once the file has opened.
        let directory = std::env::temp_dir().join(format!(
            "arcforge-capture-fresh-start-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&directory).unwrap();
        let hexadecimal: String = include_str!("../../../tests/fixtures/zip-name-evidence.hex")
            .split_whitespace()
            .collect();
        let bytes: Vec<_> = (0..hexadecimal.len())
            .step_by(2)
            .map(|offset| u8::from_str_radix(&hexadecimal[offset..offset + 2], 16).unwrap())
            .collect();
        let fixture = directory.join(DEMO_ARCHIVE);
        fs::write(&fixture, &bytes).unwrap();
        let context = egui::Context::default();
        let mut workspace = arcforge_ui_egui::ArchiveWorkspace::new(None);
        let outcome = Outcome::default();
        let mut session = Session::new(
            directory.join("client"),
            context.clone(),
            outcome.clone(),
            std::rc::Rc::default(),
        )
        .unwrap();
        assert_eq!(Scene::ALL[session.scene_index], Scene::FreshStart);
        let shell = NativeShell::default();
        let mut fresh = None;
        for frame in 0..600 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(f64::from(frame) / 60.0),
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                workspace.enable_filesystem_favorites(ui.ctx());
                workspace.show(ui);
                session.after_frame(&mut workspace, ui.ctx(), &shell);
            });
            output.textures_delta.clear();
            match &session.phase {
                Phase::AwaitingPaint(ReadyScene::FreshStart(ready)) => {
                    fresh = Some(ready.clone());
                    session.event_sender.send(Event::Painted).unwrap();
                }
                Phase::AwaitingPaint(_) => session.event_sender.send(Event::Painted).unwrap(),
                Phase::Saving => session.event_sender.send(Event::Saved).unwrap(),
                _ if session.finished() => break,
                _ => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        drop(session);
        drop(workspace);
        drop(context);
        let result = outcome.lock().unwrap().take();
        assert_eq!(fs::read(&fixture).unwrap(), bytes);
        fs::remove_dir_all(directory).unwrap();
        let fresh =
            fresh.unwrap_or_else(|| panic!("the fresh start never became ready: {result:?}"));
        assert_eq!(fresh.recent_archives, 0);
        assert!(fresh.startup_actions_enabled);
        assert_eq!(fresh.startup_actions, "drawn");
        assert!(fresh.files_places > 0);
        assert!(fresh.inspector_visible);
        let error = result
            .expect("scene 01 ended the run")
            .expect_err("the substitute ZIP has no Guide.txt");
        assert!(
            error.contains("capture fixture lacks Documents/Guide.txt"),
            "{error}"
        );
    }

    #[test]
    fn rejects_uniform_or_excessive_renderer_images_before_writing() {
        let invalid = [
            egui::ColorImage::new([320, 240], vec![egui::Color32::BLACK; 320 * 240]),
            egui::ColorImage::new([1, 1], vec![egui::Color32::BLACK]),
        ];
        for image in invalid {
            let shot = Shot {
                scene: Scene::Text,
                image: Some(Arc::new(image)),
                metadata: json!({}),
            };
            assert!(save_shot(Path::new("unused-capture-directory"), shot).is_err());
        }
    }
}
