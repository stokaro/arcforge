#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use arcforge_core::application_info;
use arcforge_ui_egui::ArchiveWorkspace;

#[cfg(feature = "native-capture")]
mod alert_replay;
#[cfg(target_os = "macos")]
mod app_store;
mod applications;
#[cfg(any(windows, target_os = "macos"))]
mod archive_folders;
#[cfg(feature = "native-capture")]
mod capture;
mod document_windows;
mod file_clipboard;
#[cfg(target_os = "macos")]
mod folder_access;
#[cfg(any(windows, target_os = "macos"))]
mod form_windows;
#[cfg(target_os = "linux")]
mod linux_extraction_progress;
mod open_requests;
mod platform;
#[cfg(any(
    target_os = "macos",
    windows,
    target_os = "linux",
    target_os = "freebsd"
))]
mod post_actions;
mod startup_failure;
#[cfg(feature = "native-capture")]
mod type_capture;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod wayland_drop;
mod window_size;
#[cfg(windows)]
mod windows_clipboard;
#[cfg(windows)]
mod windows_extraction;
#[cfg(all(windows, feature = "winui"))]
mod winui_trial;

#[derive(Debug, Eq, PartialEq)]
enum Startup {
    Help,
    Version,
    #[cfg(windows)]
    ChooseFileTypes,
    Desktop(Vec<PathBuf>),
    #[cfg(any(windows, target_os = "linux"))]
    FileManager(open_requests::Intent, Vec<PathBuf>),
    #[cfg(feature = "native-capture")]
    Capture(capture::Options),
    #[cfg(feature = "native-capture")]
    TypeCapture(type_capture::Options),
    #[cfg(feature = "native-capture")]
    AlertReplay(alert_replay::Options),
}

#[cfg(any(windows, target_os = "linux"))]
fn file_manager_intent(flag: &std::ffi::OsStr) -> Option<open_requests::Intent> {
    use open_requests::Intent;
    match flag.to_str()? {
        "--compress" => Some(Intent::Compress),
        "--extract-archive" => Some(Intent::Extract),
        "--test-archive" => Some(Intent::Test),
        "--open-as-folder" => Some(Intent::OpenAsFolder),
        _ => None,
    }
}

fn parse_args(args: Vec<OsString>) -> Result<Startup, &'static str> {
    #[cfg(any(windows, target_os = "linux"))]
    if let [flag, args @ ..] = args.as_slice()
        && let Some(intent) = file_manager_intent(flag)
    {
        let [separator, paths @ ..] = args else {
            return Err("file manager actions require -- before the selected paths");
        };
        if separator != "--" || paths.iter().any(|path| path.is_empty()) {
            return Err("file manager actions require -- before nonempty selected paths");
        }
        intent.validate_count(paths.len())?;
        return Ok(Startup::FileManager(
            intent,
            paths.iter().map(PathBuf::from).collect(),
        ));
    }
    match args.as_slice() {
        #[cfg(feature = "native-capture")]
        [flag, directory, separator, archive]
            if flag == "--capture-native"
                && separator == "--"
                && !directory.is_empty()
                && !archive.is_empty() =>
        {
            Ok(Startup::Capture(capture::Options {
                directory: directory.into(),
                archive: archive.into(),
            }))
        }
        #[cfg(feature = "native-capture")]
        [flag, directory, separator, archive]
            if flag == "--capture-type"
                && separator == "--"
                && !directory.is_empty()
                && !archive.is_empty() =>
        {
            Ok(Startup::TypeCapture(type_capture::Options {
                directory: directory.into(),
                archive: archive.into(),
            }))
        }
        #[cfg(feature = "native-capture")]
        [flag, inventory, answers, separator, archive]
            if flag == "--show-alerts"
                && separator == "--"
                && !inventory.is_empty()
                && !answers.is_empty()
                && !archive.is_empty() =>
        {
            Ok(Startup::AlertReplay(alert_replay::Options {
                inventory: inventory.into(),
                answers: answers.into(),
                archive: archive.into(),
            }))
        }
        #[cfg(windows)]
        [arg] if arg == "--choose-file-types" => Ok(Startup::ChooseFileTypes),
        [arg] if arg == "--help" || arg == "-h" => Ok(Startup::Help),
        [arg] if arg == "--version" || arg == "-V" => Ok(Startup::Version),
        args => {
            let (literal, paths) = match args {
                [separator, paths @ ..] if separator == "--" => (true, paths),
                paths => (false, paths),
            };
            if paths.iter().any(|path| path.is_empty()) {
                return Err("archive path must not be empty");
            }
            if !literal
                && paths
                    .iter()
                    .any(|path| path.as_encoded_bytes().starts_with(b"-"))
            {
                return Err("unknown option; use -- before a path beginning with '-'");
            }
            Ok(Startup::Desktop(paths.iter().map(PathBuf::from).collect()))
        }
    }
}

fn main() -> ExitCode {
    // The constant comes first, so an edition without archive folders is
    // compiled without the helper and its local server.
    #[cfg(any(windows, target_os = "macos"))]
    if arcforge_core::BuildVariant::CURRENT.attaches_disk_images()
        && std::env::args_os()
            .skip(1)
            .eq([std::ffi::OsStr::new("--archive-folder-helper")])
    {
        return archive_folders::serve();
    }
    let startup = match parse_args(std::env::args_os().skip(1).collect()) {
        Ok(startup) => startup,
        Err(error) => {
            attach_command_line_console();
            eprintln!("arcforge: {error}. See --help.");
            return ExitCode::from(2);
        }
    };
    let startup_request = match startup {
        #[cfg(feature = "native-capture")]
        Startup::Capture(options) => return capture::run(options),
        #[cfg(feature = "native-capture")]
        Startup::TypeCapture(options) => return type_capture::run(options),
        #[cfg(feature = "native-capture")]
        Startup::AlertReplay(options) => return alert_replay::run(options),
        #[cfg(windows)]
        Startup::ChooseFileTypes => {
            // The MSI's finish page also works on desktops without OpenGL.
            return match arcforge_platform_windows::open_default_apps("ArcForge") {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    platform::report_startup_failure(&startup_failure::Report {
                        instruction: "ArcForge could not open Default apps.",
                        content: "In Windows Settings, go to Apps > Default apps and search for ArcForge to choose which file types to open.",
                        details: error,
                    });
                    ExitCode::FAILURE
                }
            };
        }
        Startup::Version => {
            attach_command_line_console();
            let info = application_info();
            println!("{} {} ({})", info.name, info.version, info.stage);
            return ExitCode::SUCCESS;
        }
        Startup::Help => {
            attach_command_line_console();
            println!(
                "Usage: arcforge [ARCHIVE ...]\n       arcforge -- PATH [PATH ...]\n       arcforge --help | --version\n\nLaunch the ArcForge desktop with zero or more archive paths.\nDouble-click a file to open it in the default app. ZIP browsing, previews, and extraction are available.\nSingle-disk ZIP and ZIP64 support staged edits with Save and Save As. Use afc for the command line; afc help lists its commands.\nPaths may also be entered in the window or dropped into the workspace."
            );
            #[cfg(any(windows, target_os = "linux"))]
            println!(
                "\nUse arcforge --compress -- PATH [PATH ...] to review selected files in New Archive.\nUse arcforge --extract-archive -- ARCHIVE to choose an extraction destination\nor arcforge --test-archive -- ARCHIVE to check the archive."
            );
            #[cfg(any(windows, target_os = "linux"))]
            println!("Use arcforge --open-as-folder -- ARCHIVE to browse a read-only folder.");
            #[cfg(windows)]
            println!("Use arcforge --choose-file-types to open Default apps in Windows Settings.");
            return ExitCode::SUCCESS;
        }
        Startup::Desktop(paths) => open_requests::SystemRequest {
            paths,
            activated: true,
            ..Default::default()
        },
        #[cfg(any(windows, target_os = "linux"))]
        Startup::FileManager(intent, paths) => open_requests::SystemRequest {
            paths,
            activated: true,
            intent,
            ..Default::default()
        },
    };

    #[cfg(target_os = "macos")]
    {
        arcforge_platform_macos::allow_many_open_files();
        arcforge_core::archive::post_action::prepare_programs(
            arcforge_platform_macos::with_usual_open_files,
        );
    }

    arcforge_core::level::start();
    let settings = match arcforge_ui_egui::settings_path() {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("arcforge: settings persistence is disabled: {error}");
            None
        }
    };
    // Install the AppKit listener before launch events arrive. A forwarded
    // launch on Windows or Linux can exit before loading fonts or starting UI.
    let open_requests =
        match platform::OpenRequestListener::start(settings.as_deref(), &startup_request) {
            Ok(Some(listener)) => listener,
            Ok(None) => return ExitCode::SUCCESS,
            Err(error) => {
                platform::report_open_request_failure(&error, &startup_request);
                return ExitCode::FAILURE;
            }
        };
    // Read a bounded set of system font files before the UI event loop starts.
    #[cfg(windows)]
    arcforge_ui_egui::typography::prepare_with_text_size(
        arcforge_platform_windows::system_text_size_percent(),
    );
    #[cfg(not(windows))]
    arcforge_ui_egui::typography::prepare();
    // The window has to be created at its size, so the size is read before
    // the rest of the settings.
    #[cfg(not(target_os = "macos"))]
    let restored = settings
        .as_deref()
        .and_then(|path| arcforge_ui_egui::Settings::load(path).ok())
        .and_then(|settings| settings.window_size())
        .map(window_size::restored);
    #[cfg(target_os = "macos")]
    let restored = None;
    #[cfg_attr(not(all(windows, feature = "winui")), expect(unused_mut))]
    let mut options = platform::native_options(restored);
    #[cfg(all(windows, feature = "winui"))]
    winui_trial::hook_messages(&mut options);
    let result = eframe::run_native(
        "ArcForge",
        options,
        Box::new(move |creation| {
            // The store answers on a thread of its own, and every window has menus.
            let context = creation.egui_ctx.clone();
            arcforge_core::level::on_change(move || {
                let windows: Vec<_> =
                    context.input(|input| input.raw.viewports.keys().copied().collect());
                for window in windows {
                    context.request_repaint_of(window);
                }
            });
            #[cfg(target_os = "macos")]
            arcforge_store_macos::start();
            let workspace = configured_workspace(
                None,
                settings.as_deref(),
                &creation.egui_ctx,
                true,
                #[cfg(target_os = "macos")]
                None,
            );
            let root = DesktopApp {
                workspace,
                window_size: window_size::WindowSizeKeeper::new(restored),
                ..Default::default()
            };
            Ok(Box::new(document_windows::DocumentDesktop::new(
                root,
                settings,
                open_requests.connect(&creation.egui_ctx),
                startup_request,
            )))
        }),
    );
    #[cfg(any(target_os = "macos", windows))]
    if arcforge_core::BuildVariant::CURRENT.attaches_disk_images() {
        archive_folders::shutdown();
    }
    #[cfg(all(windows, feature = "winui"))]
    arcforge_platform_windows::winui::shutdown();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("arcforge: could not start the desktop application: {error}");
            let report = startup_failure::report(
                startup_failure::cause(&error),
                error.to_string(),
                platform::runs_on_arm(),
            );
            platform::report_startup_failure(&report);
            ExitCode::FAILURE
        }
    }
}

fn attach_command_line_console() {
    #[cfg(windows)]
    arcforge_platform_windows::attach_command_line_console();
}

fn desktop_workspace(path: Option<PathBuf>) -> ArchiveWorkspace {
    let workspace = ArchiveWorkspace::new(path);
    #[cfg(target_os = "macos")]
    let workspace = {
        let mut workspace = workspace;
        workspace.set_native_inspector_in_titlebar(
            std::env::var("ARCFORGE_MACOS_INSPECTOR_CHROME")
                .is_ok_and(|value| value == "integrated"),
        );
        workspace
    };
    workspace
}

fn configured_workspace(
    path: Option<PathBuf>,
    settings: Option<&std::path::Path>,
    context: &eframe::egui::Context,
    recover: bool,
    #[cfg(target_os = "macos")] activity_owner: Option<&mut ArchiveWorkspace>,
) -> ArchiveWorkspace {
    let mut workspace = desktop_workspace(path);
    #[cfg(target_os = "macos")]
    if let Some(owner) = activity_owner {
        workspace.share_activity_with(owner, context);
    }
    #[cfg(target_os = "macos")]
    folder_access::install(&mut workspace, settings);
    if let Some(settings) = settings {
        workspace.load_settings(settings.to_owned(), context);
    }
    let files = file_clipboard::support();
    platform::install_clipboard(context, files.is_available());
    platform::install_alerts(&mut workspace);
    platform::install_credentials(&mut workspace);
    workspace.set_file_clipboard(files);
    platform::install_file_icons(&mut workspace, context);
    #[cfg(target_os = "macos")]
    workspace.set_preview_image_decoder(|bytes, max_side, cancel| {
        let (size, rgba) =
            arcforge_platform_macos::decode_preview_thumbnail(bytes, max_side, || {
                cancel.is_cancelled()
            })?;
        Some(eframe::egui::ColorImage::from_rgba_premultiplied(
            size, &rgba,
        ))
    });
    #[cfg(target_os = "macos")]
    platform::install_embedded_quick_look(&mut workspace);
    #[cfg(target_os = "macos")]
    app_store::install(&mut workspace);
    #[cfg(target_os = "linux")]
    workspace.set_viewport_windows(std::sync::Arc::new(platform::SystemWindows));
    workspace.set_managed_windows();
    workspace.begin_independent_temporary_session(context, recover);
    workspace
}

#[derive(Default)]
struct DesktopApp {
    workspace: ArchiveWorkspace,
    native_shell: platform::NativeShell,
    #[cfg(any(windows, target_os = "macos"))]
    form_windows: form_windows::FormWindows,
    window_size: window_size::WindowSizeKeeper,
    #[cfg(all(windows, feature = "winui"))]
    winui_strip: winui_trial::Strip,
    open_requests: open_requests::OpenRequestRouter,
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    wayland_drops: wayland_drop::WaylandDrops,
    #[cfg(feature = "native-capture")]
    capture: Option<capture::Session>,
    #[cfg(feature = "native-capture")]
    type_capture: Option<type_capture::Session>,
    #[cfg(feature = "native-capture")]
    alert_replay: Option<alert_replay::Session>,
}

impl DesktopApp {
    /// Take the results of the background work of a second window that eframe
    /// does not show, so that notifications and later actions do not wait.
    /// `_frame` belongs to the first window.
    fn finish_work_unseen(&mut self, context: &eframe::egui::Context, _frame: &eframe::Frame) {
        #[cfg(target_os = "linux")]
        self.native_shell
            .poll_linux_extraction_progress(&mut self.workspace, context);
        self.workspace.poll_background(context);
        // An open progress window knows its owner and does not need the frame.
        #[cfg(target_os = "linux")]
        if self.native_shell.linux_extraction_progress_active() {
            self.native_shell
                .sync_linux_extraction_progress(&mut self.workspace, context, _frame);
        }
    }

    /// Show Settings, Activity and the other form windows, and apply what
    /// the user did there.
    #[cfg(any(windows, target_os = "macos"))]
    fn serve_forms(&mut self, context: &eframe::egui::Context, frame: &eframe::Frame) {
        let forms = &mut self.form_windows;
        forms.service(&mut self.workspace, frame, context);
        forms.present_question(&mut self.workspace, context);
    }
}

impl eframe::App for DesktopApp {
    fn clear_color(&self, visuals: &eframe::egui::Visuals) -> [f32; 4] {
        #[cfg(windows)]
        if self.native_shell.windows_caption_is_integrated() {
            // Clear pixels let DWM paint the backdrop and system buttons.
            return [0.0, 0.0, 0.0, 0.0];
        }
        if cfg!(target_os = "macos") && self.workspace.native_shell_failure().is_none() {
            // Native AppKit sidebar materials live below the GPU view. The
            // archive content paints its own opaque panel; only the side-pane
            // regions remain transparent to reveal those semantic materials.
            // A shell that failed to attach installed no materials (#664),
            // so that window clears opaque like the other systems.
            return [0.0, 0.0, 0.0, 0.0];
        }
        // A full-size AppKit content view exposes a narrow compositor band
        // while the transparent titlebar and the first egui frame settle.
        // Use the current system-derived panel color for that band instead of
        // eframe's translucent near-black default. Preview leaves the same
        // area visually continuous with its document chrome.
        visuals.panel_fill.to_normalized_gamma_f32()
    }

    fn raw_input_hook(
        &mut self,
        context: &eframe::egui::Context,
        input: &mut eframe::egui::RawInput,
    ) {
        self.native_shell.feed_input(context, input);
        #[cfg(feature = "native-capture")]
        if let Some(capture) = &mut self.capture {
            capture.feed_input(input);
        }
        #[cfg(target_os = "macos")]
        ArchiveWorkspace::prepare_macos_pointer_input(context, input);
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            self.wayland_drops.feed_input(input, context.zoom_factor());
            self.workspace.hold_input_under_a_dialog(input);
        }
    }

    fn logic(&mut self, context: &eframe::egui::Context, frame: &mut eframe::Frame) {
        // eframe calls only this while the window is minimized or covered,
        // which is when Finder or the Dock usually sends a file. Settings
        // and Activity can be in front then.
        #[cfg(windows)]
        self.native_shell
            .bind_archive_window(&mut self.workspace, frame);
        self.open_requests.route(&mut self.workspace, context);
        #[cfg(target_os = "linux")]
        self.native_shell
            .poll_linux_extraction_progress(&mut self.workspace, context);
        // Another window may wait for rows cut or copied here.
        self.workspace.poll_background(context);
        #[cfg(target_os = "linux")]
        self.native_shell
            .sync_linux_extraction_progress(&mut self.workspace, context, frame);
        #[cfg(any(windows, target_os = "macos"))]
        self.serve_forms(context, frame);
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let _ = frame;
        // The root pass has consumed the input options. Restore them before
        // an immediate preview viewport can process its own pointer events.
        #[cfg(target_os = "macos")]
        ArchiveWorkspace::finish_macos_pointer_input(context);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let context = eframe::egui::Context::default();
        // A pane toggled in the last frame has not been saved yet.
        self.workspace.save_layout(&context);
        if let Some(size) = self.window_size.flush() {
            self.workspace.save_window_size(size, &context);
        }
        #[cfg(windows)]
        arcforge_platform_windows::remove_notifications();
    }

    fn ui(&mut self, ui: &mut eframe::egui::Ui, frame: &mut eframe::Frame) {
        #[cfg(feature = "native-capture")]
        if self
            .capture
            .as_ref()
            .is_some_and(capture::Session::finished)
        {
            return;
        }
        #[cfg(feature = "native-capture")]
        if self
            .type_capture
            .as_ref()
            .is_some_and(type_capture::Session::finished)
        {
            return;
        }
        self.workspace.enable_filesystem_favorites(ui.ctx());
        self.native_shell
            .before_frame(&mut self.workspace, ui.ctx(), frame);
        #[cfg(all(windows, feature = "winui"))]
        self.winui_strip.show(&mut self.workspace, ui, frame);
        #[cfg(target_os = "linux")]
        self.workspace
            .set_own_window(arcforge_ui_egui::AlertParent::of(frame));
        self.workspace.show(ui);
        platform::place_x11_input_method_spot(ui.ctx(), frame);
        if self.workspace.take_inline_rename_ime_discard() {
            platform::discard_marked_text(frame);
        }
        #[cfg(feature = "native-capture")]
        if let Some(capture) = &mut self.capture {
            capture.before_native_picker(&mut self.workspace, ui.ctx());
        }
        let show_native_picker = true;
        #[cfg(target_os = "macos")]
        self.native_shell.sync_extraction_sheets(&self.workspace);
        #[cfg(windows)]
        let show_native_picker =
            self.native_shell
                .service_windows_extraction_form(&mut self.workspace, ui.ctx(), frame)
                && show_native_picker;
        #[cfg(target_os = "linux")]
        let show_native_picker =
            show_native_picker && !self.native_shell.linux_extraction_progress_active();
        // `logic` presents a question over the window it was asked in.
        // Where ArcForge draws New Archive, that window presents its own.
        let show_native_picker = show_native_picker && self.workspace.question_window().is_none();
        if show_native_picker {
            self.workspace.service_native_picker(frame, ui.ctx());
        }
        self.native_shell
            .after_frame(&mut self.workspace, ui.ctx(), frame);
        #[cfg(not(target_os = "macos"))]
        {
            let mut observation = window_size::Observation::of(ui.ctx());
            observation.moving = self.native_shell.window_moving();
            let now = std::time::Instant::now();
            let space = || platform::window_space(frame);
            let (fit, look_again) = self.window_size.fit(observation, now, space);
            if let Some(fit) = fit {
                let zoom = ui.ctx().zoom_factor();
                if let Some([width, height]) = fit.inner {
                    self.native_shell.request_inner_size(
                        ui.ctx(),
                        eframe::egui::vec2(width / zoom, height / zoom),
                    );
                }
                if let Some([left, top]) = fit.position {
                    ui.ctx()
                        .send_viewport_cmd(eframe::egui::ViewportCommand::OuterPosition(
                            eframe::egui::pos2(left / zoom, top / zoom),
                        ));
                }
            }
            if let Some(look_again) = look_again {
                ui.ctx().request_repaint_after(look_again);
            }
            let (save, again) = self.window_size.observe(observation, now);
            if let Some(size) = save {
                self.workspace.save_window_size(size, ui.ctx());
            }
            if let Some(again) = again {
                ui.ctx().request_repaint_after(again);
            }
        }
        #[cfg(feature = "native-capture")]
        if let Some(session) = &mut self.type_capture {
            session.after_frame(&mut self.workspace, ui.ctx());
        }
        #[cfg(feature = "native-capture")]
        if let Some(session) = &mut self.alert_replay {
            session.after_frame(&mut self.workspace, ui.ctx(), frame);
        }
        #[cfg(feature = "native-capture")]
        if let Some(capture) = &mut self.capture {
            #[cfg(any(windows, target_os = "macos"))]
            {
                capture.observe_form(|window| self.form_windows.window_id(window));
                if capture.shows_report_end() {
                    self.form_windows.show_report_end();
                }
            }
            capture.after_frame(&mut self.workspace, ui.ctx(), &self.native_shell);
            capture.service_native_capture_input(&self.native_shell, ui.ctx());
            if let Some(panel_id) = capture.take_panel_to_cancel() {
                self.native_shell.cancel_file_panel(panel_id);
            }
            if let Some((alert_id, answer)) = capture.take_alert_to_cancel() {
                let answered = match answer {
                    capture::AlertAnswer::Button(index) => {
                        self.native_shell.answer_alert_sheet(alert_id, index)
                    }
                    capture::AlertAnswer::Return => self.native_shell.return_alert_sheet(alert_id),
                    capture::AlertAnswer::Escape => self.native_shell.escape_alert_sheet(alert_id),
                };
                if !answered {
                    capture.alert_not_answered(alert_id, ui.ctx());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The AppKit View > Sort By and View > Columns items name the
    /// workspace's columns by their index (#703).
    #[cfg(target_os = "macos")]
    #[test]
    fn the_native_column_menus_list_the_workspace_columns_in_order() {
        let titles = arcforge_ui_egui::Column::ALL.map(arcforge_ui_egui::Column::title);
        assert_eq!(arcforge_platform_macos::ARCHIVE_COLUMNS, titles);
    }

    fn arguments(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[cfg(windows)]
    #[test]
    fn file_type_setup_only_accepts_a_standalone_switch() {
        let flag = "--choose-file-types";
        assert_eq!(parse_args(arguments(&[flag])), Ok(Startup::ChooseFileTypes));
        assert!(parse_args(arguments(&[flag, "extra"])).is_err());
        assert_eq!(
            parse_args(arguments(&["--", flag])),
            Ok(Startup::Desktop(vec![flag.into()]))
        );
    }

    #[test]
    fn startup_arguments_are_strict_and_keep_all_native_paths() {
        assert_eq!(parse_args(vec![]), Ok(Startup::Desktop(Vec::new())));
        assert_eq!(parse_args(arguments(&["--help"])), Ok(Startup::Help));
        assert_eq!(parse_args(arguments(&["-h"])), Ok(Startup::Help));
        assert_eq!(parse_args(arguments(&["--version"])), Ok(Startup::Version));
        assert_eq!(parse_args(arguments(&["-V"])), Ok(Startup::Version));
        assert_eq!(
            parse_args(arguments(&["test archive.zip"])),
            Ok(Startup::Desktop(vec!["test archive.zip".into()]))
        );
        assert_eq!(
            parse_args(arguments(&["--", "-archive.zip"])),
            Ok(Startup::Desktop(vec!["-archive.zip".into()]))
        );
        assert_eq!(
            parse_args(arguments(&["--"])),
            Ok(Startup::Desktop(Vec::new()))
        );
        assert_eq!(
            parse_args(arguments(&["first.zip", "second.zip"])),
            Ok(Startup::Desktop(vec![
                "first.zip".into(),
                "second.zip".into()
            ]))
        );
        assert_eq!(
            parse_args(arguments(&["--", "-first.zip", "-second.zip"])),
            Ok(Startup::Desktop(vec![
                "-first.zip".into(),
                "-second.zip".into()
            ]))
        );
        for invalid in [
            vec![""],
            vec!["--", ""],
            vec!["--unknown"],
            vec!["--help", "archive.zip"],
        ] {
            assert!(parse_args(arguments(&invalid)).is_err(), "{invalid:?}");
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn file_manager_actions_require_explicit_intents_and_preserve_native_inputs() {
        use open_requests::Intent;
        #[cfg(target_os = "linux")]
        use std::os::unix::ffi::OsStringExt;
        #[cfg(windows)]
        use std::os::windows::ffi::OsStringExt;

        let mut args = arguments(&["--compress", "--", "-Selection"]);
        #[cfg(target_os = "linux")]
        let native = OsString::from_vec(b"folder \xff.txt".to_vec());
        #[cfg(windows)]
        let native = OsString::from_wide(&[b'a' as u16, 0xd800]);
        args.push(native.clone());
        assert_eq!(
            parse_args(args),
            Ok(Startup::FileManager(
                Intent::Compress,
                vec!["-Selection".into(), native.into()]
            ))
        );
        assert_eq!(
            parse_args(arguments(&["--", "--compress"])),
            Ok(Startup::Desktop(vec!["--compress".into()]))
        );
        for invalid in [
            vec!["--compress"],
            vec!["--compress", "file"],
            vec!["--compress", "--"],
            vec!["--compress", "--", ""],
        ] {
            assert!(parse_args(arguments(&invalid)).is_err(), "{invalid:?}");
        }
        for (flag, intent) in [
            ("--extract-archive", Intent::Extract),
            ("--test-archive", Intent::Test),
            ("--open-as-folder", Intent::OpenAsFolder),
        ] {
            assert_eq!(
                parse_args(arguments(&[flag, "--", "-Archive 日本語.zip"])),
                Ok(Startup::FileManager(
                    intent,
                    vec!["-Archive 日本語.zip".into()]
                ))
            );
            assert!(parse_args(arguments(&[flag, "--"])).is_err());
            assert!(parse_args(arguments(&[flag, "--", "first.zip", "second.zip"])).is_err());
            assert_eq!(
                parse_args(arguments(&["--", flag])),
                Ok(Startup::Desktop(vec![flag.into()]))
            );
        }
    }

    #[cfg(feature = "native-capture")]
    #[test]
    fn developer_capture_requires_explicit_output_and_one_native_archive_path() {
        assert_eq!(
            parse_args(arguments(&[
                "--capture-native",
                "new captures",
                "--",
                "архив.zip"
            ])),
            Ok(Startup::Capture(capture::Options {
                directory: "new captures".into(),
                archive: "архив.zip".into(),
            }))
        );
        for args in [
            vec!["--capture-native"],
            vec!["--capture-native", "", "--", "archive.zip"],
            vec!["--capture-native", "output", "--", ""],
            vec!["--capture-native", "output", "archive.zip"],
            vec!["--capture-native", "output", "--", "one.zip", "two.zip"],
        ] {
            assert!(parse_args(arguments(&args)).is_err());
        }
    }

    #[cfg(feature = "native-capture")]
    #[test]
    fn type_capture_requires_explicit_output_and_one_native_archive_path() {
        assert_eq!(
            parse_args(arguments(&["--capture-type", "type", "--", "demo.zip"])),
            Ok(Startup::TypeCapture(type_capture::Options {
                directory: "type".into(),
                archive: "demo.zip".into(),
            }))
        );
        for args in [
            vec!["--capture-type"],
            vec!["--capture-type", "", "--", "demo.zip"],
            vec!["--capture-type", "type", "--", ""],
            vec!["--capture-type", "type", "demo.zip"],
        ] {
            assert!(parse_args(arguments(&args)).is_err(), "{args:?}");
        }
    }

    #[cfg(feature = "native-capture")]
    #[test]
    fn alert_replay_requires_the_inventory_the_answers_and_one_archive() {
        assert_eq!(
            parse_args(arguments(&[
                "--show-alerts",
                "in.jsonl",
                "out.jsonl",
                "--",
                "a.zip"
            ])),
            Ok(Startup::AlertReplay(alert_replay::Options {
                inventory: "in.jsonl".into(),
                answers: "out.jsonl".into(),
                archive: "a.zip".into(),
            }))
        );
        for args in [
            vec!["--show-alerts", "in.jsonl", "--", "a.zip"],
            vec!["--show-alerts", "", "out.jsonl", "--", "a.zip"],
            vec!["--show-alerts", "in.jsonl", "out.jsonl", "a.zip"],
        ] {
            assert!(parse_args(arguments(&args)).is_err(), "{args:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn startup_path_keeps_non_utf8_native_bytes() {
        use std::os::unix::ffi::OsStringExt;

        let path = OsString::from_vec(b"archive-\xff.zip".to_vec());
        assert_eq!(
            parse_args(vec![path.clone()]),
            Ok(Startup::Desktop(vec![PathBuf::from(path)]))
        );
    }
}
