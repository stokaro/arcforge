//! Light or dark appearance: the system's, or the one the user chose.
//!
//! An explicit choice also sets the native window's appearance, so the
//! title bar, the AppKit toolbar, sheets and menus match the content. The
//! choice is saved in the settings file on a thread of its own.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use arcforge_core::settings::{self, Appearance, Settings};

use super::ArchiveWorkspace;

/// How long quitting waits for a choice made just before to be written.
const SAVE_ON_EXIT: Duration = Duration::from_secs(2);

/// Saves the latest choice; choices made while a save runs collapse into
/// the newest one.
pub(super) struct SettingsSaver {
    choices: mpsc::Sender<Appearance>,
    results: mpsc::Receiver<Result<(), String>>,
}

impl SettingsSaver {
    fn start(path: PathBuf, context: egui::Context) -> Result<Self, String> {
        let (choices, pending) = mpsc::channel::<Appearance>();
        let (reply, results) = mpsc::channel();
        std::thread::Builder::new()
            .name("arcforge-settings".into())
            .spawn(move || {
                while let Ok(mut appearance) = pending.recv() {
                    appearance = pending.try_iter().last().unwrap_or(appearance);
                    let result =
                        settings::update(&path, |settings| settings.set_appearance(appearance))
                            .map(drop)
                            .map_err(|error| error.to_string());
                    if reply.send(result).is_err() {
                        return;
                    }
                    context.request_repaint();
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self { choices, results })
    }
}

impl Drop for SettingsSaver {
    /// Close the queue and wait briefly for the worker to write what is in
    /// it, so a choice made just before quitting is kept.
    fn drop(&mut self) {
        drop(std::mem::replace(&mut self.choices, mpsc::channel().0));
        let deadline = Instant::now() + SAVE_ON_EXIT;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            // Disconnected once the worker has finished.
            if self.results.recv_timeout(left).is_err() {
                break;
            }
        }
    }
}

/// The settings file in the user's configuration folder.
pub fn settings_path() -> Option<PathBuf> {
    dirs::config_dir().map(|path| path.join("ArcForge").join("settings.json"))
}

/// The label of each choice in the platform's own words.
pub(super) fn label(appearance: Appearance) -> &'static str {
    match appearance {
        // Windows Terminal and Edge say "Use system setting"; GNOME apps
        // say "Follow System Style"; Xcode says "System".
        Appearance::System if cfg!(windows) => "Use system setting",
        Appearance::System if cfg!(target_os = "macos") => "System",
        Appearance::System => "Follow System Style",
        Appearance::Light => "Light",
        Appearance::Dark => "Dark",
    }
}

/// Ask egui for `appearance`. egui then sends the native window the
/// matching `ViewportCommand::SetTheme` (its `sync_window_theme` option):
/// winit sets `NSWindow.appearance` on macOS and the dark title bar on
/// Windows, and for System clears both so they follow the OS again.
pub(super) fn apply(context: &egui::Context, appearance: Appearance) {
    context.set_theme(match appearance {
        Appearance::System => egui::ThemePreference::System,
        Appearance::Light => egui::ThemePreference::Light,
        Appearance::Dark => egui::ThemePreference::Dark,
    });
}

impl ArchiveWorkspace {
    /// Read the saved settings at `path` once at startup, before the first
    /// frame, and save later choices there. A file that cannot be read
    /// leaves the defaults and is not overwritten.
    pub fn load_settings(&mut self, path: PathBuf, context: &egui::Context) {
        match Settings::load(&path) {
            Ok(settings) => self.appearance = settings.appearance(),
            Err(error) => {
                self.status = format!(
                    "Settings could not be read ({error}). ArcForge uses its defaults and leaves the file as it is."
                );
            }
        }
        self.settings_path = Some(path);
        if self.style_initialized {
            apply(context, self.appearance);
        }
    }

    pub fn appearance(&self) -> Appearance {
        self.appearance
    }

    /// The View > Appearance choice: apply it now and save it.
    pub fn set_appearance(&mut self, appearance: Appearance, context: &egui::Context) {
        if appearance == self.appearance {
            return;
        }
        self.appearance = appearance;
        apply(context, appearance);
        let Some(path) = self.settings_path.clone() else {
            return;
        };
        if self.settings_saver.is_none() {
            match SettingsSaver::start(path, context.clone()) {
                Ok(saver) => self.settings_saver = Some(saver),
                Err(error) => {
                    self.status = format!("The appearance could not be saved: {error}");
                    return;
                }
            }
        }
        if let Some(saver) = &self.settings_saver
            && saver.choices.send(appearance).is_err()
        {
            self.settings_saver = None;
            self.status = "The appearance could not be saved: the settings worker stopped.".into();
        }
    }

    /// Show `appearance` without saving it, for a capture scene.
    #[cfg(feature = "native-capture")]
    pub fn show_appearance(&mut self, appearance: Appearance, context: &egui::Context) {
        self.appearance = appearance;
        apply(context, appearance);
    }

    pub(super) fn poll_settings(&mut self) {
        let Some(saver) = &self.settings_saver else {
            return;
        };
        let failed = saver.results.try_iter().filter_map(Result::err).last();
        if let Some(error) = failed {
            self.status = format!("The appearance could not be saved: {error}");
        }
    }
}
