//! Light or dark appearance: the system's, or the one the user chose.
//!
//! An explicit choice also sets the native window's appearance, so the
//! title bar, the AppKit toolbar, sheets and menus match the content. The
//! choice is saved in the settings file (see `preferences`).

use arcforge_core::settings::Appearance;

use super::ArchiveWorkspace;
use super::preferences::Change;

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
        self.save_setting(Change::Appearance(appearance), context);
    }

    /// Show `appearance` without saving it, for a capture scene.
    #[cfg(feature = "native-capture")]
    pub fn show_appearance(&mut self, appearance: Appearance, context: &egui::Context) {
        self.appearance = appearance;
        apply(context, appearance);
    }

}
