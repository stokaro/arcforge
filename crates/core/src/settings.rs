//! Application settings that persist between launches.
//!
//! The file is a JSON object. Keys this version does not know stay in the
//! file when it saves, so an older ArcForge does not drop what a newer one
//! wrote. A value this version cannot read falls back to its default.

use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::archive::StreamLimits;

/// Most bytes read from a settings file. Settings are a handful of keys.
pub const MAX_SETTINGS_BYTES: u64 = 64 * 1024;

const APPEARANCE: &str = "appearance";
const SHOW_HIDDEN_FILES: &str = "show_hidden_files";
const FAVORITES_VISIBLE: &str = "favorites_visible";
const INSPECTOR_VISIBLE: &str = "inspector_visible";
const LIST_VIEW: &str = "list_view";
const ZIP_WRITE_PROFILE: &str = "zip_write_profile";
const WINDOW: &str = "window";

/// How the archive list shows entries.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ListView {
    /// Folders with disclosure triangles, as Finder's list view.
    #[default]
    Outline,
    /// Every entry in one list with its path.
    List,
}

impl ListView {
    pub const ALL: [Self; 2] = [Self::Outline, Self::List];

    /// The value stored in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Self::Outline => "outline",
            Self::List => "list",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|view| view.key() == key)
    }
}

/// The main window's size in logical points and whether it was maximized.
/// Its place is left to the window manager: a saved position can be off
/// every screen once a display is gone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowSize {
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

impl WindowSize {
    /// Sizes outside this range are not restored.
    pub const MIN: [f32; 2] = [200.0, 150.0];
    pub const MAX: f32 = 16_384.0;

    fn valid(self) -> bool {
        let fits = |value: f32, min: f32| value.is_finite() && (min..=Self::MAX).contains(&value);
        fits(self.width, Self::MIN[0]) && fits(self.height, Self::MIN[1])
    }
}

/// Light or dark interface, or the system's choice.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Appearance {
    /// Follow the system appearance, and change when it changes.
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// The value stored in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|appearance| appearance.key() == key)
    }
}

/// Bounded desktop limits for creating and rewriting ZIP archives.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ZipWriteProfile {
    #[default]
    Standard,
    LargeArchives,
}

impl ZipWriteProfile {
    fn key(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::LargeArchives => "large_archives",
        }
    }

    pub fn limits(self) -> StreamLimits {
        const GIB: u64 = 1024 * 1024 * 1024;
        let standard = StreamLimits::default();
        match self {
            Self::Standard => standard,
            Self::LargeArchives => StreamLimits {
                max_entry_bytes: 16 * GIB,
                max_total_bytes: 64 * GIB,
                max_read_bytes: 160 * GIB,
                operation_timeout: std::time::Duration::from_secs(30 * 60),
                ..standard
            },
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    values: Map<String, Value>,
}

impl Settings {
    pub fn zip_write_profile(&self) -> ZipWriteProfile {
        match self.values.get(ZIP_WRITE_PROFILE).and_then(Value::as_str) {
            Some("large_archives") => ZipWriteProfile::LargeArchives,
            _ => ZipWriteProfile::Standard,
        }
    }

    pub fn set_zip_write_profile(&mut self, profile: ZipWriteProfile) {
        self.values
            .insert(ZIP_WRITE_PROFILE.into(), Value::from(profile.key()));
    }

    pub fn appearance(&self) -> Appearance {
        self.values
            .get(APPEARANCE)
            .and_then(Value::as_str)
            .and_then(Appearance::from_key)
            .unwrap_or_default()
    }

    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.values
            .insert(APPEARANCE.into(), Value::from(appearance.key()));
    }

    /// Whether Favorites list entries the platform treats as hidden. Off by
    /// default, as in Finder, Explorer and GNOME Files.
    pub fn show_hidden_files(&self) -> bool {
        self.values
            .get(SHOW_HIDDEN_FILES)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub fn set_show_hidden_files(&mut self, show: bool) {
        self.values
            .insert(SHOW_HIDDEN_FILES.into(), Value::from(show));
    }

    /// Whether the Favorites pane is shown. Shown by default.
    pub fn favorites_visible(&self) -> bool {
        self.flag(FAVORITES_VISIBLE, true)
    }

    pub fn set_favorites_visible(&mut self, visible: bool) {
        self.values
            .insert(FAVORITES_VISIBLE.into(), Value::from(visible));
    }

    /// Whether the Inspector pane is shown. Shown by default.
    pub fn inspector_visible(&self) -> bool {
        self.flag(INSPECTOR_VISIBLE, true)
    }

    pub fn set_inspector_visible(&mut self, visible: bool) {
        self.values
            .insert(INSPECTOR_VISIBLE.into(), Value::from(visible));
    }

    /// The list view a newly opened archive starts in.
    pub fn list_view(&self) -> ListView {
        self.values
            .get(LIST_VIEW)
            .and_then(Value::as_str)
            .and_then(ListView::from_key)
            .unwrap_or_default()
    }

    pub fn set_list_view(&mut self, view: ListView) {
        self.values
            .insert(LIST_VIEW.into(), Value::from(view.key()));
    }

    /// The saved main window size, when there is a usable one.
    pub fn window_size(&self) -> Option<WindowSize> {
        let window = self.values.get(WINDOW)?.as_object()?;
        let number = |key: &str| window.get(key)?.as_f64().map(|value| value as f32);
        let size = WindowSize {
            width: number("width")?,
            height: number("height")?,
            maximized: window
                .get("maximized")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        };
        size.valid().then_some(size)
    }

    /// Save `size`; a size that could not be restored is not saved.
    pub fn set_window_size(&mut self, size: WindowSize) {
        if !size.valid() {
            return;
        }
        let mut window = Map::new();
        window.insert("width".into(), Value::from(size.width.round() as f64));
        window.insert("height".into(), Value::from(size.height.round() as f64));
        window.insert("maximized".into(), Value::from(size.maximized));
        self.values.insert(WINDOW.into(), Value::Object(window));
    }

    fn flag(&self, key: &str, default: bool) -> bool {
        self.values
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(default)
    }

    /// Read the settings at `path`. A missing file gives the defaults.
    pub fn load(path: &Path) -> Result<Self, SettingsError> {
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(SettingsError::Io(error.to_string())),
        };
        let mut bytes = Vec::new();
        file.take(MAX_SETTINGS_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| SettingsError::Io(error.to_string()))?;
        if bytes.len() as u64 > MAX_SETTINGS_BYTES {
            return Err(SettingsError::TooLarge);
        }
        match serde_json::from_slice(&bytes) {
            Ok(Value::Object(values)) => Ok(Self { values }),
            Ok(_) => Err(SettingsError::Invalid("not a JSON object".into())),
            Err(error) => Err(SettingsError::Invalid(error.to_string())),
        }
    }

    /// Write the settings to `path`, creating its folder. The new file
    /// replaces the old one in a single rename, so a reader never sees a
    /// partial file. A settings file that links elsewhere, as dotfile
    /// managers set up, is replaced where it points, and keeps its
    /// permissions on Unix.
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        let resolved = fs::canonicalize(path).ok();
        let path = resolved.as_deref().unwrap_or(path);
        let mut bytes = serde_json::to_vec_pretty(&self.values)
            .map_err(|error| SettingsError::Invalid(error.to_string()))?;
        bytes.push(b'\n');
        if bytes.len() as u64 > MAX_SETTINGS_BYTES {
            return Err(SettingsError::TooLarge);
        }
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .ok_or_else(|| SettingsError::Io("the settings path has no folder".into()))?;
        fs::create_dir_all(parent).map_err(|error| SettingsError::Io(error.to_string()))?;
        let staged = Staged::new(parent)?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged.path)
            .map_err(|error| SettingsError::Io(error.to_string()))?;
        file.write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|error| SettingsError::Io(error.to_string()))?;
        drop(file);
        #[cfg(unix)]
        if let Ok(existing) = fs::metadata(path) {
            fs::set_permissions(&staged.path, existing.permissions())
                .map_err(|error| SettingsError::Io(error.to_string()))?;
        }
        fs::rename(&staged.path, path).map_err(|error| SettingsError::Io(error.to_string()))?;
        staged.published();
        Ok(())
    }
}

/// Read the current file, apply `change` and write the result back, so a
/// change from another ArcForge window since this one started is kept.
/// A file that cannot be read is left as it is.
pub fn update(path: &Path, change: impl FnOnce(&mut Settings)) -> Result<Settings, SettingsError> {
    let mut settings = Settings::load(path)?;
    change(&mut settings);
    settings.save(path)?;
    Ok(settings)
}

/// A uniquely named file next to the settings, removed unless published.
struct Staged {
    path: PathBuf,
    published: bool,
}

impl Staged {
    fn new(parent: &Path) -> Result<Self, SettingsError> {
        let mut random = [0_u8; 8];
        getrandom::fill(&mut random).map_err(|error| SettingsError::Io(error.to_string()))?;
        let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(Self {
            path: parent.join(format!(".settings-{token}.tmp")),
            published: false,
        })
    }

    fn published(mut self) {
        self.published = true;
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsError {
    Io(String),
    TooLarge,
    Invalid(String),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "{error}"),
            Self::TooLarge => write!(
                formatter,
                "the settings file is larger than {} KiB",
                MAX_SETTINGS_BYTES / 1024
            ),
            Self::Invalid(error) => write!(formatter, "the settings file is not valid: {error}"),
        }
    }
}

impl std::error::Error for SettingsError {}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "arcforge-settings-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn unrecognized_zip_write_profile_is_bounded_until_the_user_changes_it() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        fs::write(&path, br#"{"zip_write_profile":"future","other":true}"#).unwrap();
        let settings =
            update(&path, |settings| settings.set_appearance(Appearance::Light)).unwrap();
        let limits = settings.zip_write_profile().limits();
        let defaults = StreamLimits::default();
        assert_eq!(limits.max_entries, defaults.max_entries);
        assert_eq!(limits.max_entry_bytes, defaults.max_entry_bytes);
        assert_eq!(limits.max_total_bytes, defaults.max_total_bytes);
        assert_eq!(limits.max_read_bytes, defaults.max_read_bytes);
        assert_eq!(limits.operation_timeout, defaults.operation_timeout);
        let values: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(values["zip_write_profile"], "future");
        assert_eq!(values["other"], true);
    }

    #[test]
    fn a_missing_file_gives_the_system_appearance() {
        let folder = Folder::new();
        let settings = Settings::load(&folder.0.join("settings.json")).unwrap();
        assert_eq!(settings.appearance(), Appearance::System);
    }

    #[test]
    fn a_saved_appearance_is_read_back_and_creates_the_folder() {
        let folder = Folder::new();
        let path = folder.0.join("ArcForge").join("settings.json");
        for appearance in Appearance::ALL {
            let saved = update(&path, |settings| settings.set_appearance(appearance)).unwrap();
            assert_eq!(saved.appearance(), appearance);
            assert_eq!(Settings::load(&path).unwrap().appearance(), appearance);
        }
        // Only the settings file is left: the staged copy was renamed.
        assert_eq!(names(&folder.0), ["ArcForge"]);
        assert_eq!(names(&folder.0.join("ArcForge")), ["settings.json"]);
    }

    #[test]
    fn hidden_files_are_off_until_chosen_and_a_wrong_value_falls_back() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        assert!(!Settings::load(&path).unwrap().show_hidden_files());
        update(&path, |settings| settings.set_show_hidden_files(true)).unwrap();
        let settings = Settings::load(&path).unwrap();
        assert!(settings.show_hidden_files());
        assert_eq!(settings.appearance(), Appearance::System);
        fs::write(&path, br#"{"show_hidden_files": "yes"}"#).unwrap();
        assert!(!Settings::load(&path).unwrap().show_hidden_files());
    }

    #[test]
    fn panes_list_view_and_window_size_are_read_back_with_defaults() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        let settings = Settings::load(&path).unwrap();
        assert!(settings.favorites_visible());
        assert!(settings.inspector_visible());
        assert_eq!(settings.list_view(), ListView::Outline);
        assert_eq!(settings.window_size(), None);
        let size = WindowSize {
            width: 1100.4,
            height: 700.6,
            maximized: true,
        };
        update(&path, |settings| {
            settings.set_favorites_visible(false);
            settings.set_inspector_visible(false);
            settings.set_list_view(ListView::List);
            settings.set_window_size(size);
        })
        .unwrap();
        let settings = Settings::load(&path).unwrap();
        assert!(!settings.favorites_visible());
        assert!(!settings.inspector_visible());
        assert_eq!(settings.list_view(), ListView::List);
        assert_eq!(
            settings.window_size(),
            Some(WindowSize {
                width: 1100.0,
                height: 701.0,
                maximized: true
            })
        );
    }

    #[test]
    fn a_window_size_that_cannot_be_restored_is_ignored() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        for window in [
            r#"{"width": 10, "height": 700}"#,
            r#"{"width": 1000, "height": 100000}"#,
            r#"{"width": "wide", "height": 700}"#,
            r#"{"height": 700}"#,
            r#"[1000, 700]"#,
        ] {
            fs::write(
                &path,
                format!(r#"{{"window": {window}, "list_view": "icons"}}"#),
            )
            .unwrap();
            let settings = Settings::load(&path).unwrap();
            assert_eq!(settings.window_size(), None, "{window}");
            assert_eq!(settings.list_view(), ListView::Outline);
        }
        let mut settings = Settings::default();
        settings.set_window_size(WindowSize {
            width: f32::NAN,
            height: 700.0,
            maximized: false,
        });
        assert_eq!(settings.window_size(), None);
        // A window saved without the maximized flag is not maximized.
        fs::write(&path, br#"{"window": {"width": 1000, "height": 700}}"#).unwrap();
        assert!(
            !Settings::load(&path)
                .unwrap()
                .window_size()
                .unwrap()
                .maximized
        );
    }

    #[test]
    fn saving_keeps_keys_from_a_newer_version() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        fs::write(
            &path,
            br#"{"appearance": "sepia", "toolbar": {"items": ["extract"]}}"#,
        )
        .unwrap();
        let settings = Settings::load(&path).unwrap();
        assert_eq!(settings.appearance(), Appearance::System);
        update(&path, |settings| settings.set_appearance(Appearance::Dark)).unwrap();
        let written: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(written["appearance"], "dark");
        assert_eq!(written["toolbar"]["items"][0], "extract");
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_is_updated_where_it_points_with_its_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let folder = Folder::new();
        let target = folder.0.join("dotfiles").join("settings.json");
        fs::create_dir(target.parent().unwrap()).unwrap();
        fs::write(&target, b"{}").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        let link = folder.0.join("settings.json");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        update(&link, |settings| settings.set_appearance(Appearance::Dark)).unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            Settings::load(&target).unwrap().appearance(),
            Appearance::Dark
        );
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(names(target.parent().unwrap()), ["settings.json"]);
    }

    #[test]
    fn an_unreadable_file_is_reported_and_left_unchanged() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        for (bytes, expected) in [
            (b"[1, 2]".to_vec(), "not a JSON object"),
            (b"{\"appearance\": ".to_vec(), "EOF"),
            (vec![b' '; MAX_SETTINGS_BYTES as usize + 1], "larger than"),
        ] {
            fs::write(&path, &bytes).unwrap();
            let error = update(&path, |settings| settings.set_appearance(Appearance::Dark))
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{error}");
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        assert_eq!(names(&folder.0), ["settings.json"]);
    }
}
