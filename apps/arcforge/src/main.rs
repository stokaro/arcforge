use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use arcforge_core::application_info;
use arcforge_ui_egui::ArchiveWorkspace;

#[cfg(feature = "native-capture")]
mod capture;
mod applications;
mod platform;
#[cfg(feature = "native-capture")]
mod type_capture;

#[derive(Debug, Eq, PartialEq)]
enum Startup {
    Help,
    Version,
    Desktop(Option<PathBuf>),
    #[cfg(feature = "native-capture")]
    Capture(capture::Options),
    #[cfg(feature = "native-capture")]
    TypeCapture(type_capture::Options),
}

fn parse_args(args: Vec<OsString>) -> Result<Startup, &'static str> {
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
        [] => Ok(Startup::Desktop(None)),
        [arg] if arg == "--help" || arg == "-h" => Ok(Startup::Help),
        [arg] if arg == "--version" || arg == "-V" => Ok(Startup::Version),
        [arg] if arg == "--" => Ok(Startup::Desktop(None)),
        [separator, path] if separator == "--" && !path.is_empty() => {
            Ok(Startup::Desktop(Some(PathBuf::from(path))))
        }
        [path] if path.is_empty() => Err("archive path must not be empty"),
        [path] if path.as_encoded_bytes().starts_with(b"-") => {
            Err("unknown option; use -- before a path beginning with '-'")
        }
        [path] => Ok(Startup::Desktop(Some(PathBuf::from(path)))),
        _ => Err("expected at most one archive path"),
    }
}

fn main() -> ExitCode {
    let startup = match parse_args(std::env::args_os().skip(1).collect()) {
        Ok(startup) => startup,
        Err(error) => {
            eprintln!("arcforge: {error}. See --help.");
            return ExitCode::from(2);
        }
    };
    let path = match startup {
        #[cfg(feature = "native-capture")]
        Startup::Capture(options) => return capture::run(options),
        #[cfg(feature = "native-capture")]
        Startup::TypeCapture(options) => return type_capture::run(options),
        Startup::Version => {
            let info = application_info();
            println!("{} {} ({})", info.name, info.version, info.stage);
            return ExitCode::SUCCESS;
        }
        Startup::Help => {
            println!(
                "Usage: arcforge [ARCHIVE]\n       arcforge -- PATH\n       arcforge --help | --version\n\nLaunch the ArcForge desktop with an optional ZIP path.\nDouble-click a file to open it in the default app. ZIP browsing, previews, and extraction are available.\nClassic ZIP supports staged rename and deletion with Save and Save As. Use arcforge-cli for command discovery.\nPaths may also be entered in the window or dropped into the workspace."
            );
            return ExitCode::SUCCESS;
        }
        Startup::Desktop(path) => path,
    };

    // Read a bounded set of system font files before the UI event loop starts.
    arcforge_ui_egui::typography::prepare();
    let options = platform::native_options();
    match eframe::run_native(
        "ArcForge",
        options,
        Box::new(move |creation| {
            let mut workspace = ArchiveWorkspace::new(path);
            // A few bytes, read once before the window first draws, so it
            // opens in the saved appearance.
            if let Some(settings) = arcforge_ui_egui::settings_path() {
                workspace.load_settings(settings, &creation.egui_ctx);
            }
            platform::install_alerts(&mut workspace);
            Ok(Box::new(DesktopApp {
                workspace,
                ..Default::default()
            }))
        }),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("arcforge: could not start the desktop application: {error}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Default)]
struct DesktopApp {
    workspace: ArchiveWorkspace,
    native_shell: platform::NativeShell,
    #[cfg(feature = "native-capture")]
    capture: Option<capture::Session>,
    #[cfg(feature = "native-capture")]
    type_capture: Option<type_capture::Session>,
}

impl eframe::App for DesktopApp {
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
        self.workspace.show(ui);
        #[cfg(feature = "native-capture")]
        if let Some(capture) = &mut self.capture {
            capture.before_native_picker(&mut self.workspace, ui.ctx());
        }
        self.workspace.service_native_picker(frame, ui.ctx());
        self.native_shell
            .after_frame(&mut self.workspace, ui.ctx(), frame);
        #[cfg(feature = "native-capture")]
        if let Some(session) = &mut self.type_capture {
            session.after_frame(&mut self.workspace, ui.ctx());
        }
        #[cfg(feature = "native-capture")]
        if let Some(capture) = &mut self.capture {
            let panel = self.native_shell.active_file_panel();
            let alert = self.native_shell.active_alert_sheet();
            capture.after_frame(
                &mut self.workspace,
                ui.ctx(),
                self.native_shell.window_id(),
                panel,
                alert,
            );
            capture.service_native_shortcut(&self.native_shell, ui.ctx());
            if let Some(panel_id) = capture.take_panel_to_cancel() {
                self.native_shell.cancel_file_panel(panel_id);
            }
            // Cancel is the alert's second button on macOS: Save, Cancel,
            // Don't Save.
            if let Some(alert_id) = capture.take_alert_to_cancel()
                && !self.native_shell.answer_alert_sheet(alert_id, 1)
            {
                capture.alert_not_answered(alert_id, ui.ctx());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn startup_arguments_are_strict_and_allow_one_native_path() {
        assert_eq!(parse_args(vec![]), Ok(Startup::Desktop(None)));
        assert_eq!(parse_args(arguments(&["--help"])), Ok(Startup::Help));
        assert_eq!(parse_args(arguments(&["-h"])), Ok(Startup::Help));
        assert_eq!(parse_args(arguments(&["--version"])), Ok(Startup::Version));
        assert_eq!(parse_args(arguments(&["-V"])), Ok(Startup::Version));
        assert_eq!(
            parse_args(arguments(&["test archive.zip"])),
            Ok(Startup::Desktop(Some("test archive.zip".into())))
        );
        assert_eq!(
            parse_args(arguments(&["--", "-archive.zip"])),
            Ok(Startup::Desktop(Some("-archive.zip".into())))
        );
        assert_eq!(parse_args(arguments(&["--"])), Ok(Startup::Desktop(None)));
        for invalid in [
            vec![""],
            vec!["--", ""],
            vec!["--unknown"],
            vec!["first.zip", "second.zip"],
            vec!["--help", "archive.zip"],
            vec!["--", "first.zip", "second.zip"],
        ] {
            assert!(parse_args(arguments(&invalid)).is_err(), "{invalid:?}");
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

    #[cfg(unix)]
    #[test]
    fn startup_path_keeps_non_utf8_native_bytes() {
        use std::os::unix::ffi::OsStringExt;

        let path = OsString::from_vec(b"archive-\xff.zip".to_vec());
        assert_eq!(
            parse_args(vec![path.clone()]),
            Ok(Startup::Desktop(Some(PathBuf::from(path))))
        );
    }
}
