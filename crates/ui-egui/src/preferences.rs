//! Choices the user makes in menus, kept in the settings file between
//! launches: the appearance, whether Favorites show hidden files, which
//! panes are shown, the list view and, outside macOS, the window size.
//!
//! The file is read once at startup, before the first frame. Later changes
//! are written on a thread of their own, so the UI never waits for the disk.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use arcforge_core::settings::{self, Appearance, ListView, Settings, WindowSize};

use super::ArchiveWorkspace;
use super::jobs::ViewMode;

/// How long quitting waits for a choice made just before to be written.
const SAVE_ON_EXIT: Duration = Duration::from_secs(2);

/// One choice to save.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Change {
    Appearance(Appearance),
    ShowHiddenFiles(bool),
    Panes { favorites: bool, inspector: bool },
    ListView(ViewMode),
    Window(WindowSize),
}

impl Change {
    fn apply(self, settings: &mut Settings) {
        match self {
            Self::Appearance(appearance) => settings.set_appearance(appearance),
            Self::ShowHiddenFiles(show) => settings.set_show_hidden_files(show),
            Self::Panes {
                favorites,
                inspector,
            } => {
                settings.set_favorites_visible(favorites);
                settings.set_inspector_visible(inspector);
            }
            Self::ListView(mode) => settings.set_list_view(list_view(mode)),
            Self::Window(size) => settings.set_window_size(size),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Appearance(_) => "appearance",
            Self::ShowHiddenFiles(_) => "hidden files choice",
            Self::Panes { .. } => "pane layout",
            Self::ListView(_) => "list view",
            Self::Window(_) => "window size",
        }
    }
}

fn list_view(mode: ViewMode) -> ListView {
    match mode {
        ViewMode::Outline => ListView::Outline,
        ViewMode::Flat => ListView::List,
    }
}

fn view_mode(view: ListView) -> ViewMode {
    match view {
        ListView::Outline => ViewMode::Outline,
        ListView::List => ViewMode::Flat,
    }
}

/// Saves choices in the order they were made. Choices made while a save
/// runs are written together by the next one.
pub(super) struct SettingsSaver {
    changes: mpsc::Sender<Change>,
    results: mpsc::Receiver<Result<(), String>>,
}

impl SettingsSaver {
    fn start(path: PathBuf, context: egui::Context) -> Result<Self, String> {
        let (changes, pending) = mpsc::channel::<Change>();
        let (reply, results) = mpsc::channel();
        std::thread::Builder::new()
            .name("arcforge-settings".into())
            .spawn(move || {
                while let Ok(first) = pending.recv() {
                    let batch: Vec<Change> =
                        std::iter::once(first).chain(pending.try_iter()).collect();
                    let result = settings::update(&path, |settings| {
                        for change in &batch {
                            change.apply(settings);
                        }
                    })
                    .map(drop)
                    .map_err(|error| {
                        let mut names: Vec<&str> =
                            batch.iter().map(|change| change.name()).collect();
                        names.dedup();
                        format!("The {} could not be saved: {error}", names.join(" and "))
                    });
                    if reply.send(result).is_err() {
                        return;
                    }
                    context.request_repaint();
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self { changes, results })
    }
}

impl Drop for SettingsSaver {
    /// Close the queue and wait briefly for the worker to write what is in
    /// it, so a choice made just before quitting is kept.
    fn drop(&mut self) {
        drop(std::mem::replace(&mut self.changes, mpsc::channel().0));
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

impl ArchiveWorkspace {
    pub fn hidden_files_shown(&self) -> bool {
        self.show_hidden_files
    }

    /// Show or leave out hidden entries in Favorites without saving the
    /// choice. Cached folders are scanned again.
    pub(super) fn set_hidden_files_shown(&mut self, show: bool) {
        self.show_hidden_files = show;
        if let Some(browser) = &mut self.filesystem {
            browser.set_show_hidden(show);
            self.rebuild_favorites_rows();
        }
    }

    /// Read the saved settings at `path` once at startup, before the first
    /// frame, and save later choices there. A file that cannot be read
    /// leaves the defaults and is not overwritten.
    pub fn load_settings(&mut self, path: PathBuf, context: &egui::Context) {
        match Settings::load(&path) {
            Ok(settings) => {
                self.appearance = settings.appearance();
                self.set_hidden_files_shown(settings.show_hidden_files());
                self.show_sidebar = settings.favorites_visible();
                self.show_inspector = settings.inspector_visible();
                self.saved_panes = (self.show_sidebar, self.show_inspector);
                self.preferred_view = view_mode(settings.list_view());
                if self.document.is_none() {
                    self.view_mode = self.preferred_view;
                    self.applied_view_mode = self.preferred_view;
                }
            }
            Err(error) => {
                self.settings_unreadable = true;
                self.status = format!(
                    "Settings could not be read ({error}). ArcForge uses its defaults and leaves the file as it is."
                );
            }
        }
        self.settings_path = Some(path);
        if self.style_initialized {
            super::appearance::apply(context, self.appearance);
        }
    }

    /// Queue `change` for the settings file, when there is one.
    pub(super) fn save_setting(&mut self, change: Change, context: &egui::Context) {
        let Some(path) = self.settings_path.clone() else {
            return;
        };
        if self.settings_saver.is_none() {
            match SettingsSaver::start(path, context.clone()) {
                Ok(saver) => self.settings_saver = Some(saver),
                Err(error) => {
                    self.status = format!("The {} could not be saved: {error}", change.name());
                    return;
                }
            }
        }
        if let Some(saver) = &self.settings_saver
            && saver.changes.send(change).is_err()
        {
            self.settings_saver = None;
            self.status = format!(
                "The {} could not be saved: the settings worker stopped.",
                change.name()
            );
        }
    }

    /// Save the Favorites and Inspector visibility once it differs from
    /// what was saved, whichever command, shortcut or button changed it.
    pub(super) fn save_pane_changes(&mut self, context: &egui::Context) {
        let panes = (self.show_sidebar, self.show_inspector);
        if panes != self.saved_panes {
            self.saved_panes = panes;
            self.save_setting(
                Change::Panes {
                    favorites: panes.0,
                    inspector: panes.1,
                },
                context,
            );
        }
    }

    /// Save the main window's size, for platforms where ArcForge restores
    /// it itself. macOS keeps the frame with AppKit.
    ///
    /// Not when the file could not be read: the save would be refused, and
    /// its error would replace the one that says why.
    pub fn save_window_size(&mut self, size: WindowSize, context: &egui::Context) {
        if !self.settings_unreadable {
            self.save_setting(Change::Window(size), context);
        }
    }

    /// Save layout changes not saved yet, before quitting.
    pub fn save_layout(&mut self, context: &egui::Context) {
        self.save_pane_changes(context);
    }

    pub(super) fn poll_settings(&mut self) {
        let Some(saver) = &self.settings_saver else {
            return;
        };
        if let Some(error) = saver.results.try_iter().filter_map(Result::err).last() {
            self.status = error;
        }
    }
}
