//! Application settings that persist between launches.
//!
//! The file is a JSON object. Keys this version does not know stay in a
//! supported schema when it saves. A value this version cannot read falls
//! back to its default. Files with a newer schema are read-only.

mod filters;
mod presets;
#[cfg(any(target_os = "macos", test))]
pub mod preview_policy;
mod recent;
pub mod saved;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

pub use presets::{DROP_BAR_LIMIT, ImportedPreset, NameInUse};
pub use recent::RecentArchiveChange;

use crate::activity::{ActivityRetention, Lock};
use crate::archive::{AppleDoubleChoice, StreamLimits};
use crate::jobs::JobConcurrency;
use crate::{BuildVariant, Edition, EditionFeature};

/// Most bytes read from a settings file: a handful of keys, and the filters
/// and presets the user saved. Versions before these read 64 KiB and refuse a
/// bigger file.
pub const MAX_SETTINGS_BYTES: u64 = 1024 * 1024;

/// Names a folder that keeps the settings, for a copy of ArcForge that
/// leaves the user's own alone.
pub const PORTABLE_HOME: &str = "ARCFORGE_PORTABLE_HOME";
const SETTINGS_FILE: &str = "settings.json";

const APPEARANCE: &str = "appearance";
const SHOW_HIDDEN_FILES: &str = "show_hidden_files";
const USE_SYSTEM_VIEWER_FOR_PREVIEWS: &str = "use_system_viewer_for_previews";
const OPEN_ARCHIVES_AS_FOLDERS: &str = "open_archives_as_folders";
const FAVORITES_VISIBLE: &str = "favorites_visible";
const INSPECTOR_VISIBLE: &str = "inspector_visible";
const LIST_VIEW: &str = "list_view";
const LARGE_LIST_ICONS: &str = "large_list_icons";
const ARCHIVE_COLUMNS: &str = "archive_columns";
const AUTO_SIZE_COLUMNS: &str = "auto_size_columns";
const ARCHIVE_COLUMN_WIDTHS: &str = "archive_column_widths";
const ARCHIVE_COLUMN_ORDER: &str = "archive_column_order";
const FOLDERS_FIRST: &str = "folders_first";

/// One width slot for each bit in the archive column visibility mask.
pub const ARCHIVE_COLUMN_SLOTS: usize = u16::BITS as usize;
pub const MIN_ARCHIVE_COLUMN_WIDTH: u16 = 40;
pub const MAX_ARCHIVE_COLUMN_WIDTH: u16 = 16_384;
const EXTRACTION_OPTIONS: &str = "extraction_options";
const NEW_ARCHIVE_STEPS: &str = "new_archive_steps";
const ZIP_WRITE_PROFILE: &str = "zip_write_profile";
const APPLE_DOUBLE: &str = "apple_double";
const LAST_NEW_ARCHIVE: &str = "last_new_archive";
/// The key before the choice covered every format (#553). A file that has
/// it and not [`APPLE_DOUBLE`] is migrated when it is loaded.
const LEGACY_TAR_APPLE_DOUBLE: &str = "tar_apple_double";
const WINDOW: &str = "window";
const SCHEMA_VERSION: &str = "schema_version";
const FAVORITE_PLACES: &str = "favorite_places";
const PANE_SIZES: &str = "pane_sizes";
const DESKTOP_TOOLBAR: &str = "desktop_toolbar";
const DESKTOP_TOOLBAR_VISIBLE: &str = "desktop_toolbar_visible";
const PREFERRED_EDITORS: &str = "preferred_editors";
const SIZE_UNITS: &str = "size_units";
const RELATIVE_DATES: &str = "relative_dates";
const LEAVE_OUT_DOWNLOAD_MARK: &str = "leave_out_download_mark";
const JOB_CONCURRENCY: &str = "job_concurrency";
const ACTIVITY_RETENTION: &str = "activity_retention";
const NOT_ARCHIVES: &str = "not_archives";
const LIST_EVERY_VOLUME: &str = "list_every_volume";

/// Documents and books packed as archives, which their own applications
/// open. The user can change the list.
pub const DEFAULT_NOT_ARCHIVES: &[&str] = &[
    "docx", "docm", "xlsx", "xlsm", "pptx", "pptm", "odt", "ods", "odp", "pages", "numbers", "key",
    "epub",
];
const MAX_NOT_ARCHIVES: usize = 200;
const MAX_EXTENSION_BYTES: usize = 32;

/// Settings written by this ArcForge version. Missing versions are the
/// original schema and migrate in memory; future versions retain their value.
pub const CURRENT_SETTINGS_VERSION: u64 = 1;
/// Keep Favorites and their monitoring work bounded.
pub const MAX_FAVORITE_PLACES: usize = 32;
const MAX_FAVORITE_LABEL_BYTES: usize = 256;
const MAX_FAVORITE_PATH_BYTES: usize = 16 * 1024;

/// One user-managed filesystem place. `path` remains a native path; `label`
/// is display-only and is never parsed back into a path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FavoritePlace {
    pub path: PathBuf,
    pub label: String,
}

/// Preferred pane widths in logical points. Rendering clamps them to the
/// current window, retaining the preference for a larger window or display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneSizes {
    pub favorites: f32,
    pub inspector: f32,
}

impl PaneSizes {
    const MIN: f32 = 80.0;
    const MAX: f32 = 4_096.0;

    fn valid(self) -> bool {
        [self.favorites, self.inspector]
            .into_iter()
            .all(|value| value.is_finite() && (Self::MIN..=Self::MAX).contains(&value))
    }
}

/// How the archive list shows entries.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ListView {
    /// Folders with disclosure triangles, as Finder's list view.
    #[default]
    Outline,
    /// Every entry in one list with its path.
    List,
    /// Every entry in one list by basename.
    FlatList,
    /// One column for each level of the open folder.
    Columns,
    /// An icon grid for the open folder.
    Icons,
}

impl ListView {
    pub const ALL: [Self; 5] = [
        Self::Outline,
        Self::List,
        Self::FlatList,
        Self::Columns,
        Self::Icons,
    ];

    /// The value stored in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Self::Outline => "outline",
            Self::List => "list",
            Self::FlatList => "flat_list",
            Self::Columns => "columns",
            Self::Icons => "icons",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|view| view.key() == key)
    }
}

/// Commands that may appear in the Windows and Linux toolbar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolbarItem {
    Files,
    Open,
    Add,
    Extract,
    Test,
    Save,
    Undo,
    Delete,
    View,
    Search,
    Inspector,
}

impl ToolbarItem {
    #[cfg(windows)]
    pub const DEFAULT_ORDER: [Self; 11] = [
        Self::Files,
        Self::Open,
        Self::Add,
        Self::Extract,
        Self::Test,
        Self::Save,
        Self::Undo,
        Self::View,
        Self::Inspector,
        Self::Delete,
        Self::Search,
    ];

    #[cfg(not(windows))]
    pub const DEFAULT_ORDER: [Self; 9] = [
        Self::Files,
        Self::Open,
        Self::Add,
        Self::Extract,
        Self::Save,
        Self::Delete,
        Self::View,
        Self::Search,
        Self::Inspector,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Open => "open",
            Self::Add => "add",
            Self::Extract => "extract",
            Self::Test => "test",
            Self::Undo => "undo",
            Self::Save => "save",
            Self::Delete => "delete",
            Self::View => "view",
            Self::Search => "search",
            Self::Inspector => "inspector",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ToolbarLabels {
    #[default]
    Automatic,
    Icons,
    IconsAndText,
    Text,
}

impl ToolbarLabels {
    fn key(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Icons => "icons",
            Self::IconsAndText => "icons_and_text",
            Self::Text => "text",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DesktopToolbar {
    pub labels: ToolbarLabels,
    items: [(ToolbarItem, bool); ToolbarItem::DEFAULT_ORDER.len()],
}

impl Default for DesktopToolbar {
    fn default() -> Self {
        Self {
            labels: ToolbarLabels::Automatic,
            items: ToolbarItem::DEFAULT_ORDER.map(|item| {
                (
                    item,
                    !cfg!(windows) || !matches!(item, ToolbarItem::Delete | ToolbarItem::Search),
                )
            }),
        }
    }
}

impl DesktopToolbar {
    pub fn items(&self) -> &[(ToolbarItem, bool)] {
        &self.items
    }

    pub fn set_visible(&mut self, item: ToolbarItem, visible: bool) {
        if let Some((_, current)) = self
            .items
            .iter_mut()
            .find(|(candidate, _)| *candidate == item)
        {
            *current = visible;
        }
    }

    pub fn swap(&mut self, first: usize, second: usize) {
        if first < self.items.len() && second < self.items.len() {
            self.items.swap(first, second);
        }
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

/// The user's limits for creating and rewriting ZIP archives. No Limits,
/// the default, has no entry count, size, read or time limit: the user
/// started the write, sees its progress and can stop it, and the stage still
/// keeps the free-space reserve of its volume. Standard keeps the documented
/// short limits; Large Archives raises the sizes and the time and has no
/// entry count.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ZipWriteProfile {
    #[default]
    NoLimits,
    Standard,
    LargeArchives,
}

impl ZipWriteProfile {
    pub const ALL: [Self; 3] = [Self::NoLimits, Self::Standard, Self::LargeArchives];

    /// The value stored in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Self::NoLimits => "no_limits",
            Self::Standard => "standard",
            Self::LargeArchives => "large_archives",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::NoLimits => "No limits",
            Self::Standard => "Standard",
            Self::LargeArchives => "Large archives",
        }
    }

    pub fn limits(self) -> StreamLimits {
        const GIB: u64 = 1024 * 1024 * 1024;
        let standard = StreamLimits::default();
        match self {
            Self::NoLimits => StreamLimits::user_started(),
            // The user chose the profile for work they start: a decoder of
            // the source takes the memory it needs while it is available.
            Self::Standard => StreamLimits {
                decoder_memory: crate::archive::DecoderMemory::Available,
                ..standard
            },
            Self::LargeArchives => StreamLimits {
                max_entries: u64::MAX,
                max_entry_bytes: 16 * GIB,
                max_total_bytes: 64 * GIB,
                max_read_bytes: 160 * GIB,
                operation_timeout: std::time::Duration::from_secs(30 * 60),
                decoder_memory: crate::archive::DecoderMemory::Available,
            },
        }
    }
}

/// What the settings or a preset say about the macOS metadata in archives.
/// An extraction itself has an [`AppleDoubleChoice`] and never asks: a host
/// that can ask does so for [`Self::Ask`], and any other one takes the
/// default of the system and says so in its report.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AppleDoublePolicy {
    Ask,
    Always(AppleDoubleChoice),
}

impl AppleDoublePolicy {
    /// What this system offers: Apply only on macOS.
    #[cfg(target_os = "macos")]
    pub const AVAILABLE: &'static [Self] = &[
        Self::Ask,
        Self::Always(AppleDoubleChoice::Apply),
        Self::Always(AppleDoubleChoice::Keep),
        Self::Always(AppleDoubleChoice::Skip),
    ];
    #[cfg(not(target_os = "macos"))]
    pub const AVAILABLE: &'static [Self] = &[
        Self::Ask,
        Self::Always(AppleDoubleChoice::Keep),
        Self::Always(AppleDoubleChoice::Skip),
    ];

    pub fn is_available(self) -> bool {
        Self::AVAILABLE.contains(&self)
    }

    /// The name in the settings file, a preset and JSON.
    pub fn key(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Always(choice) => choice.key(),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        if key == Self::Ask.key() {
            return Some(Self::Ask);
        }
        AppleDoubleChoice::from_key(key).map(Self::Always)
    }

    /// The choice of an extraction that cannot ask.
    pub fn without_asking(self) -> AppleDoubleChoice {
        match self {
            Self::Ask => AppleDoubleChoice::default(),
            Self::Always(choice) => choice,
        }
    }
}

impl Default for AppleDoublePolicy {
    fn default() -> Self {
        Self::Always(AppleDoubleChoice::default())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    values: Map<String, Value>,
}

/// How sizes are written.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SizeUnits {
    /// KiB, MiB, GiB: powers of 1024.
    #[default]
    Binary,
    /// KB, MB, GB: powers of 1000, as Finder and GNOME Files count.
    Decimal,
}

impl SizeUnits {
    pub const ALL: [Self; 2] = [Self::Binary, Self::Decimal];

    fn key(self) -> &'static str {
        match self {
            Self::Binary => "binary",
            Self::Decimal => "decimal",
        }
    }
}

fn retention_key(retention: ActivityRetention) -> &'static str {
    match retention {
        ActivityRetention::Session => "session",
        ActivityRetention::Last100 => "last_100",
        ActivityRetention::Last1000 => "last_1000",
    }
}

/// Filename extensions typed as a list, such as ".docx, XLSX pptx", without
/// dots, case and repetition. A word that is no extension is left out.
pub fn extension_list(text: &str) -> Vec<String> {
    extensions(
        text.split(|character: char| character.is_whitespace() || matches!(character, ',' | ';')),
    )
}

/// Whether `list`, from [`Settings::not_archives`], names the extension of
/// `path`: a document, though it may hold an archive inside.
pub fn is_not_archive(list: &[String], path: &Path) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| list.contains(&extension.to_lowercase()))
}

fn extensions<'a>(words: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    for word in words {
        let word = word
            .trim_start_matches('*')
            .trim_start_matches('.')
            .to_lowercase();
        let valid = !word.is_empty()
            && word.len() <= MAX_EXTENSION_BYTES
            && word.chars().all(|character| {
                character.is_alphanumeric() || matches!(character, '-' | '_' | '+')
            });
        if valid && !list.contains(&word) && list.len() < MAX_NOT_ARCHIVES {
            list.push(word);
        }
    }
    list
}

impl Settings {
    /// Start a new extraction review with More options open.
    pub fn extraction_options(&self) -> bool {
        self.flag(EXTRACTION_OPTIONS, false)
    }

    pub fn set_extraction_options(&mut self, expanded: bool) {
        self.values
            .insert(EXTRACTION_OPTIONS.into(), expanded.into());
    }

    /// Start directly on Files instead of the short New Archive form.
    pub fn new_archive_steps(&self) -> bool {
        self.flag(NEW_ARCHIVE_STEPS, false)
    }

    pub fn set_new_archive_steps(&mut self, steps: bool) {
        self.values.insert(NEW_ARCHIVE_STEPS.into(), steps.into());
    }

    /// Schema recorded by the file. An unversioned file reports zero.
    pub fn schema_version(&self) -> u64 {
        self.values
            .get(SCHEMA_VERSION)
            .and_then(Value::as_u64)
            .unwrap_or(0)
    }

    /// A newer ArcForge may interpret even known keys differently.
    pub fn uses_newer_schema(&self) -> bool {
        self.schema_version() > CURRENT_SETTINGS_VERSION
    }

    fn check_writable(&self) -> Result<(), SettingsError> {
        if self.uses_newer_schema() {
            return Err(SettingsError::NewerVersion);
        }
        Ok(())
    }

    pub fn desktop_toolbar(&self) -> DesktopToolbar {
        let mut layout = DesktopToolbar::default();
        let Some(value) = self.values.get(DESKTOP_TOOLBAR) else {
            return layout;
        };
        layout.labels = match value["labels"].as_str() {
            Some("icons") => ToolbarLabels::Icons,
            Some("icons_and_text") => ToolbarLabels::IconsAndText,
            Some("text") => ToolbarLabels::Text,
            _ => ToolbarLabels::Automatic,
        };
        let mut next = 0;
        if let Some(items) = value["items"].as_array() {
            for entry in items {
                let Some(id) = entry["id"].as_str() else {
                    continue;
                };
                if let Some(index) = layout.items[next..]
                    .iter()
                    .position(|(item, _)| item.key() == id)
                {
                    layout.items[next..=next + index].rotate_right(1);
                    layout.items[next].1 = entry["visible"].as_bool().unwrap_or(true);
                    next += 1;
                }
            }
        }
        layout
    }

    pub fn desktop_toolbar_visible(&self) -> bool {
        self.flag(DESKTOP_TOOLBAR_VISIBLE, true)
    }

    pub fn set_desktop_toolbar_visible(&mut self, visible: bool) {
        self.values
            .insert(DESKTOP_TOOLBAR_VISIBLE.into(), Value::from(visible));
    }

    pub fn set_desktop_toolbar(&mut self, layout: DesktopToolbar) {
        let newer_schema = self.uses_newer_schema();
        let mut previous = self
            .values
            .remove(DESKTOP_TOOLBAR)
            .and_then(|value| match value {
                Value::Object(object) => Some(object),
                _ => None,
            })
            .unwrap_or_default();
        let saved_items = match previous.remove("items") {
            Some(Value::Array(items)) => items,
            _ => Vec::new(),
        };
        let mut items: Vec<Value> = layout
            .items()
            .iter()
            .map(|(item, visible)| {
                let id = item.key();
                let mut entry = saved_items
                    .iter()
                    .find(|value| value["id"].as_str() == Some(id))
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                entry.insert("id".into(), Value::from(id));
                entry.insert("visible".into(), Value::from(*visible));
                Value::Object(entry)
            })
            .collect();
        if newer_schema {
            // The newer version may still use commands this version skips.
            // Keep their saved entries along with the other extension fields.
            items.extend(saved_items.into_iter().filter(|entry| {
                entry["id"].as_str().is_some_and(|id| {
                    !ToolbarItem::DEFAULT_ORDER
                        .iter()
                        .any(|item| item.key() == id)
                })
            }));
        }
        previous.insert("labels".into(), Value::from(layout.labels.key()));
        previous.insert("items".into(), Value::Array(items));
        self.values
            .insert(DESKTOP_TOOLBAR.into(), Value::Object(previous));
    }

    /// The saved ZIP write profile. Only a choice the user makes writes it,
    /// and Reset Settings removes it, so a saved `standard` is the user's own
    /// choice and stays, and no saved value is the default, No Limits. A
    /// value this version does not know, which a newer ArcForge may have
    /// written, keeps the Standard limits until the user chooses again.
    pub fn zip_write_profile(&self) -> ZipWriteProfile {
        match self.values.get(ZIP_WRITE_PROFILE) {
            None => ZipWriteProfile::default(),
            Some(value) => ZipWriteProfile::ALL
                .into_iter()
                .find(|profile| value.as_str() == Some(profile.key()))
                .unwrap_or(ZipWriteProfile::Standard),
        }
    }

    pub fn set_zip_write_profile(&mut self, profile: ZipWriteProfile) {
        self.values
            .insert(ZIP_WRITE_PROFILE.into(), Value::from(profile.key()));
    }

    /// What extracting an archive does with its AppleDouble members, the
    /// macOS metadata choice, in every format. Only a choice the user makes
    /// writes it, and Reset Settings removes it. No saved value, a value
    /// this version does not know, or one this system does not offer, such
    /// as Apply in settings that a Mac shares, is the system's default.
    pub fn apple_double(&self) -> AppleDoublePolicy {
        self.saved_apple_double().unwrap_or_default()
    }

    /// The same, or `None` when the system's default applies.
    pub(crate) fn saved_apple_double(&self) -> Option<AppleDoublePolicy> {
        self.values
            .get(APPLE_DOUBLE)
            .and_then(Value::as_str)
            .and_then(AppleDoublePolicy::from_key)
            .filter(|policy| policy.is_available())
    }

    pub fn set_apple_double(&mut self, policy: AppleDoublePolicy) {
        self.values.remove(LEGACY_TAR_APPLE_DOUBLE);
        self.values
            .insert(APPLE_DOUBLE.into(), Value::from(policy.key()));
    }

    /// Carry the choice saved under the TAR-only key to the key for every
    /// format, unchanged, value and all.
    fn migrate_apple_double(&mut self) {
        if let Some(value) = self.values.remove(LEGACY_TAR_APPLE_DOUBLE) {
            self.values.entry(APPLE_DOUBLE).or_insert(value);
        }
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

    /// Whether macOS prefers the system viewer for eligible previews.
    pub fn use_system_viewer_for_previews(&self) -> bool {
        self.flag(USE_SYSTEM_VIEWER_FOR_PREVIEWS, true)
    }

    pub fn set_use_system_viewer_for_previews(&mut self, use_system: bool) {
        self.values
            .insert(USE_SYSTEM_VIEWER_FOR_PREVIEWS.into(), use_system.into());
    }

    /// Whether an archive that Finder opens in ArcForge is also shown as a
    /// folder there. Off by default.
    pub fn opens_archives_as_folders(&self) -> bool {
        self.flag(OPEN_ARCHIVES_AS_FOLDERS, false)
    }

    pub fn set_opens_archives_as_folders(&mut self, folders: bool) {
        self.values
            .insert(OPEN_ARCHIVES_AS_FOLDERS.into(), folders.into());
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

    /// User-managed places in their saved order. Malformed, foreign-platform,
    /// empty and duplicate paths are ignored independently instead of making
    /// the whole settings file unreadable.
    pub fn favorite_places(&self) -> Vec<FavoritePlace> {
        let Some(items) = self.values.get(FAVORITE_PLACES).and_then(Value::as_array) else {
            return Vec::new();
        };
        let mut places = Vec::new();
        for item in items.iter().take(MAX_FAVORITE_PLACES) {
            let Some(item) = item.as_object() else {
                continue;
            };
            let Some(label) = item.get("label").and_then(Value::as_str) else {
                continue;
            };
            if label.is_empty() || label.len() > MAX_FAVORITE_LABEL_BYTES {
                continue;
            }
            let Some(path) = item.get("path").and_then(decode_native_path) else {
                continue;
            };
            if path.as_os_str().is_empty()
                || path.as_os_str().as_encoded_bytes().len() > MAX_FAVORITE_PATH_BYTES
                || places
                    .iter()
                    .any(|place: &FavoritePlace| place.path == path)
            {
                continue;
            }
            places.push(FavoritePlace {
                path,
                label: label.to_owned(),
            });
        }
        places
    }

    /// Replace user-managed Favorites. Invalid entries are left out and the
    /// caller's order is retained.
    pub fn set_favorite_places(&mut self, places: &[FavoritePlace]) {
        let mut values = Vec::new();
        let mut paths = Vec::<PathBuf>::new();
        for place in places.iter().take(MAX_FAVORITE_PLACES) {
            if place.label.is_empty()
                || place.label.len() > MAX_FAVORITE_LABEL_BYTES
                || place.path.as_os_str().is_empty()
                || place.path.as_os_str().as_encoded_bytes().len() > MAX_FAVORITE_PATH_BYTES
                || paths.contains(&place.path)
            {
                continue;
            }
            let mut item = Map::new();
            item.insert("label".into(), Value::from(place.label.clone()));
            item.insert("path".into(), encode_native_path(&place.path));
            values.push(Value::Object(item));
            paths.push(place.path.clone());
        }
        self.values
            .insert(FAVORITE_PLACES.into(), Value::Array(values));
    }

    pub fn pane_sizes(&self) -> Option<PaneSizes> {
        let values = self.values.get(PANE_SIZES)?.as_object()?;
        let number = |key: &str| values.get(key)?.as_f64().map(|value| value as f32);
        let sizes = PaneSizes {
            favorites: number("favorites")?,
            inspector: number("inspector")?,
        };
        sizes.valid().then_some(sizes)
    }

    pub fn set_pane_sizes(&mut self, sizes: PaneSizes) {
        if !sizes.valid() {
            return;
        }
        let mut values = Map::new();
        values.insert(
            "favorites".into(),
            Value::from(sizes.favorites.round() as f64),
        );
        values.insert(
            "inspector".into(),
            Value::from(sizes.inspector.round() as f64),
        );
        self.values.insert(PANE_SIZES.into(), Value::Object(values));
    }

    pub fn archive_columns(&self) -> Option<u16> {
        self.values
            .get(ARCHIVE_COLUMNS)
            .and_then(Value::as_u64)
            .and_then(|value| u16::try_from(value).ok())
    }

    pub fn auto_size_columns(&self) -> bool {
        self.values
            .get(AUTO_SIZE_COLUMNS)
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }

    pub fn set_archive_columns(&mut self, mask: u16, auto_size: bool) {
        self.values
            .insert(ARCHIVE_COLUMNS.into(), Value::from(mask));
        self.values
            .insert(AUTO_SIZE_COLUMNS.into(), Value::from(auto_size));
    }

    pub fn archive_column_widths(&self) -> [u16; ARCHIVE_COLUMN_SLOTS] {
        let mut widths = [0; ARCHIVE_COLUMN_SLOTS];
        if let Some(values) = self
            .values
            .get(ARCHIVE_COLUMN_WIDTHS)
            .and_then(Value::as_array)
        {
            for (width, value) in widths.iter_mut().zip(values) {
                if let Some(value) = value.as_u64().and_then(|value| u16::try_from(value).ok())
                    && (MIN_ARCHIVE_COLUMN_WIDTH..=MAX_ARCHIVE_COLUMN_WIDTH).contains(&value)
                {
                    *width = value;
                }
            }
        }
        widths
    }

    pub fn set_archive_column_widths(&mut self, widths: [u16; ARCHIVE_COLUMN_SLOTS]) {
        self.values
            .insert(ARCHIVE_COLUMN_WIDTHS.into(), Value::from(widths.to_vec()));
    }

    /// The columns from left to right, each by its bit in the visibility
    /// mask. Empty for the default order.
    pub fn archive_column_order(&self) -> Vec<u8> {
        self.values
            .get(ARCHIVE_COLUMN_ORDER)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .take(ARCHIVE_COLUMN_SLOTS)
            .filter_map(|value| value.as_u64().and_then(|value| u8::try_from(value).ok()))
            .filter(|column| usize::from(*column) < ARCHIVE_COLUMN_SLOTS)
            .collect()
    }

    pub fn set_archive_column_order(&mut self, order: &[u8]) {
        if order.is_empty() {
            self.values.remove(ARCHIVE_COLUMN_ORDER);
        } else {
            self.values
                .insert(ARCHIVE_COLUMN_ORDER.into(), Value::from(order.to_vec()));
        }
    }

    pub fn folders_first(&self) -> bool {
        self.values
            .get(FOLDERS_FIRST)
            .and_then(Value::as_bool)
            .unwrap_or_default()
    }

    pub fn set_folders_first(&mut self, value: bool) {
        self.values.insert(FOLDERS_FIRST.into(), Value::from(value));
    }

    pub fn large_list_icons(&self) -> bool {
        self.values
            .get(LARGE_LIST_ICONS)
            .and_then(Value::as_bool)
            .unwrap_or_default()
    }

    pub fn set_large_list_icons(&mut self, value: bool) {
        self.values
            .insert(LARGE_LIST_ICONS.into(), Value::from(value));
    }

    /// Application identifiers chosen by the user for filename extensions.
    /// The desktop resolves them against its registered handlers at launch.
    pub fn preferred_editors(&self) -> BTreeMap<String, String> {
        self.values
            .get(PREFERRED_EDITORS)
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(extension, id)| {
                let id = id.as_str().filter(|id| !id.is_empty())?;
                (!extension.is_empty()).then(|| (extension.clone(), id.to_owned()))
            })
            .collect()
    }

    /// Change one association without discarding choices made in another window.
    pub fn set_preferred_editor(&mut self, extension: &str, id: Option<&str>) {
        let mut editors = self
            .values
            .remove(PREFERRED_EDITORS)
            .and_then(|value| match value {
                Value::Object(editors) => Some(editors),
                _ => None,
            })
            .unwrap_or_default();
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            editors.insert(extension.to_owned(), Value::from(id));
        } else {
            editors.remove(extension);
        }
        if !editors.is_empty() {
            self.values
                .insert(PREFERRED_EDITORS.into(), Value::Object(editors));
        }
    }

    pub fn size_units(&self) -> SizeUnits {
        let key = self.values.get(SIZE_UNITS).and_then(Value::as_str);
        SizeUnits::ALL
            .into_iter()
            .find(|units| Some(units.key()) == key)
            .unwrap_or_default()
    }

    pub fn set_size_units(&mut self, units: SizeUnits) {
        self.values.insert(SIZE_UNITS.into(), units.key().into());
    }

    /// Whether today's and yesterday's times show a word for the day.
    pub fn relative_dates(&self) -> bool {
        self.flag(RELATIVE_DATES, false)
    }

    pub fn set_relative_dates(&mut self, relative: bool) {
        self.values.insert(RELATIVE_DATES.into(), relative.into());
    }

    /// Whether extracted files go without the archive's mark of a download.
    /// The system then does not check programs among them.
    pub fn leave_out_download_mark(&self) -> bool {
        self.flag(LEAVE_OUT_DOWNLOAD_MARK, false)
    }

    pub fn set_leave_out_download_mark(&mut self, leave_out: bool) {
        self.values
            .insert(LEAVE_OUT_DOWNLOAD_MARK.into(), leave_out.into());
    }

    pub fn job_concurrency(&self) -> JobConcurrency {
        let saved = self.values.get(JOB_CONCURRENCY).and_then(Value::as_u64);
        JobConcurrency::ALL
            .into_iter()
            .find(|choice| choice.fixed().map(|limit| limit as u64) == saved)
            .unwrap_or_default()
    }

    pub fn set_job_concurrency(&mut self, choice: JobConcurrency) {
        if let Some(limit) = choice.fixed() {
            self.values.insert(JOB_CONCURRENCY.into(), limit.into());
        } else {
            self.values.remove(JOB_CONCURRENCY);
        }
    }

    pub fn activity_retention(&self) -> ActivityRetention {
        let key = self.values.get(ACTIVITY_RETENTION).and_then(Value::as_str);
        ActivityRetention::ALL
            .into_iter()
            .find(|retention| Some(retention_key(*retention)) == key)
            .unwrap_or_default()
    }

    pub fn set_activity_retention(&mut self, retention: ActivityRetention) {
        self.values
            .insert(ACTIVITY_RETENTION.into(), retention_key(retention).into());
    }

    /// Extensions of files that hold an archive but are not treated as one.
    pub fn not_archives(&self) -> Vec<String> {
        match self.values.get(NOT_ARCHIVES).and_then(Value::as_array) {
            Some(list) => extensions(list.iter().filter_map(Value::as_str)),
            None => DEFAULT_NOT_ARCHIVES
                .iter()
                .map(|&extension| extension.to_owned())
                .collect(),
        }
    }

    pub fn set_not_archives(&mut self, list: &[String]) {
        if list == DEFAULT_NOT_ARCHIVES {
            self.values.remove(NOT_ARCHIVES);
        } else {
            self.values.insert(NOT_ARCHIVES.into(), list.into());
        }
    }

    /// Whether Files lists the second and later volumes of a set too.
    pub fn list_every_volume(&self) -> bool {
        self.flag(LIST_EVERY_VOLUME, false)
    }

    pub fn set_list_every_volume(&mut self, every: bool) {
        self.values.insert(LIST_EVERY_VOLUME.into(), every.into());
    }

    /// Remove only settings ArcForge currently owns. Keys written by a newer
    /// version or another tool stay intact.
    pub fn reset_owned(&mut self) {
        self.reset_owned_in(BuildVariant::Full.into());
    }

    /// The Mac settings sheet resets preferences and layout. Presets can
    /// own Keychain references, so keep their original records, including
    /// ones from a newer release. Defaults and program approvals still go.
    #[cfg(target_os = "macos")]
    pub fn reset_preferences_in(&mut self, edition: Edition) {
        use crate::archive::{FilterRules, preset::Preset};
        use saved::SavedValue;

        let presets = self.values.remove(Preset::KEY);
        let mut filters = self.values.remove(FilterRules::KEY);
        if edition.has(EditionFeature::Automation)
            && let Some(Value::Array(records)) = &mut filters
        {
            // A newer record is not ours to delete. Keep its exact JSON.
            records.retain(|record| {
                !record.as_object().is_some_and(|item| {
                    item.len() == 3
                        && item.get("name").is_some_and(Value::is_string)
                        && item.get("id").is_some_and(Value::is_string)
                        && item
                            .get("value")
                            .is_some_and(|v| FilterRules::read(v).is_ok())
                })
            });
            if records.is_empty() {
                filters = None;
            }
        }
        self.reset_owned_in(edition);
        if let Some(value) = presets {
            self.values.insert(Preset::KEY.into(), value);
        }
        if let Some(value) = filters {
            self.values.insert(FilterRules::KEY.into(), value);
        }
    }

    /// The same in `edition`, which shares the settings with the other
    /// editions: what it does not show stays too.
    pub fn reset_owned_in(&mut self, edition: Edition) {
        #[cfg(target_os = "macos")]
        self.values.remove(USE_SYSTEM_VIEWER_FOR_PREVIEWS);
        #[cfg(target_os = "macos")]
        if edition.variant.attaches_disk_images() {
            self.values.remove(OPEN_ARCHIVES_AS_FOLDERS);
        }
        if edition.has(EditionFeature::Automation) {
            for key in [
                <crate::archive::FilterRules as saved::SavedValue>::KEY,
                <crate::archive::preset::Preset as saved::SavedValue>::KEY,
                presets::DEFAULT_PRESETS,
                presets::APPROVED_PROGRAMS,
                presets::DROP_BAR_PRESETS,
            ] {
                self.values.remove(key);
            }
        }
        for key in [
            APPEARANCE,
            SHOW_HIDDEN_FILES,
            FAVORITES_VISIBLE,
            INSPECTOR_VISIBLE,
            LIST_VIEW,
            LARGE_LIST_ICONS,
            ARCHIVE_COLUMNS,
            AUTO_SIZE_COLUMNS,
            ARCHIVE_COLUMN_WIDTHS,
            ARCHIVE_COLUMN_ORDER,
            FOLDERS_FIRST,
            ZIP_WRITE_PROFILE,
            NEW_ARCHIVE_STEPS,
            EXTRACTION_OPTIONS,
            LAST_NEW_ARCHIVE,
            APPLE_DOUBLE,
            LEGACY_TAR_APPLE_DOUBLE,
            WINDOW,
            FAVORITE_PLACES,
            PANE_SIZES,
            DESKTOP_TOOLBAR,
            DESKTOP_TOOLBAR_VISIBLE,
            PREFERRED_EDITORS,
            SIZE_UNITS,
            RELATIVE_DATES,
            LEAVE_OUT_DOWNLOAD_MARK,
            JOB_CONCURRENCY,
            ACTIVITY_RETENTION,
            NOT_ARCHIVES,
            LIST_EVERY_VOLUME,
        ] {
            self.values.remove(key);
        }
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
            Ok(Value::Object(values)) => {
                let mut settings = Self { values };
                if !settings.uses_newer_schema() {
                    // A list that cannot be read would be lost with the next change.
                    for key in [
                        <crate::archive::FilterRules as saved::SavedValue>::KEY,
                        <crate::archive::preset::Preset as saved::SavedValue>::KEY,
                    ] {
                        if settings
                            .values
                            .get(key)
                            .is_some_and(|list| !list.is_array())
                        {
                            return Err(SettingsError::Invalid(format!("“{key}” is not a list")));
                        }
                    }
                }
                settings.migrate_apple_double();
                Ok(settings)
            }
            Ok(_) => Err(SettingsError::Invalid("not a JSON object".into())),
            Err(error) => Err(SettingsError::Invalid(error.to_string())),
        }
    }

    /// Write the settings to `path`, creating its folder. The new file
    /// replaces the old one in a single rename, so a reader never sees a
    /// partial file. A settings file that links elsewhere, as dotfile
    /// managers set up, is replaced where it points, and keeps its
    /// permissions on Unix, except that a file containing recent archives
    /// is readable only by its owner. A newer schema is never replaced.
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        self.check_writable()?;
        let (path, _lock) = locked_settings_path(path);
        Self::load(&path)?.check_writable()?;
        self.write(&path)
    }

    /// Write under the lock after checking the schema of the source and destination.
    fn write(&self, path: &Path) -> Result<(), SettingsError> {
        let mut values = self.values.clone();
        values
            .entry(SCHEMA_VERSION)
            .or_insert_with(|| Value::from(CURRENT_SETTINGS_VERSION));
        let encode = |values: &Map<String, Value>| {
            serde_json::to_vec_pretty(values)
                .map_err(|error| SettingsError::Invalid(error.to_string()))
        };
        let mut bytes = encode(&values)?;
        // A bookmark cache can be rebuilt after the next authorization.
        // Keep saving the user's settings if the cache cannot fit.
        if bytes.len() as u64 >= MAX_SETTINGS_BYTES
            && values.remove(recent::RECENT_ARCHIVE_BOOKMARKS).is_some()
        {
            bytes = encode(&values)?;
        }
        bytes.push(b'\n');
        if bytes.len() as u64 > MAX_SETTINGS_BYTES {
            return Err(SettingsError::TooLarge);
        }
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .ok_or_else(|| SettingsError::Io("the settings path has no folder".into()))?;
        fs::create_dir_all(parent).map_err(|error| SettingsError::Io(error.to_string()))?;
        replace_settings_file(
            path,
            parent,
            &bytes,
            values.contains_key(recent::RECENT_ARCHIVES)
                || values.contains_key(recent::RECENT_ARCHIVE_BOOKMARKS),
        )
    }
}

/// Put `bytes` at `path`, in the folder `parent`. The complete file replaces
/// the old one in a single rename.
pub(crate) fn replace_file(path: &Path, parent: &Path, bytes: &[u8]) -> Result<(), SettingsError> {
    replace_settings_file(path, parent, bytes, false)
}

fn replace_settings_file(
    path: &Path,
    parent: &Path,
    bytes: &[u8],
    owner_only: bool,
) -> Result<(), SettingsError> {
    let staged = Staged::new(parent)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if owner_only {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = owner_only;
    let mut file = options
        .open(&staged.path)
        .map_err(|error| SettingsError::Io(error.to_string()))?;
    #[cfg(target_os = "macos")]
    if owner_only {
        arcforge_platform_fs::clear_staging_acl(&file)
            .map_err(|error| SettingsError::Io(error.to_string()))?;
    }
    file.write_all(bytes)
        .and_then(|()| crate::durable::sync_all(&file))
        .map_err(|error| SettingsError::Io(error.to_string()))?;
    drop(file);
    #[cfg(unix)]
    if !owner_only && let Ok(existing) = fs::metadata(path) {
        fs::set_permissions(&staged.path, existing.permissions())
            .map_err(|error| SettingsError::Io(error.to_string()))?;
    }
    fs::rename(&staged.path, path).map_err(|error| SettingsError::Io(error.to_string()))?;
    staged.published();
    Ok(())
}

/// Keep other processes from changing the settings between this one's read
/// and its write (#778). Without the lock file, as in a folder that cannot
/// be written, the save says what is wrong.
pub(crate) fn lock(path: &Path) -> Option<Lock> {
    if let Some(folder) = path.parent() {
        let _ = fs::create_dir_all(folder);
    }
    Lock::take(path).ok()
}

/// A symlink managed by a dotfile tool may move. Check and write the same
/// target under the same lock, even if the symlink is changed in between.
fn locked_settings_path(path: &Path) -> (PathBuf, Option<Lock>) {
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let lock = lock(&path);
    (path, lock)
}

/// Read the current file, apply `change` and write the result back, so a
/// change from another ArcForge window since this one started is kept.
/// A file that cannot be read or was written by a newer version is left as it is.
pub fn update(path: &Path, change: impl FnOnce(&mut Settings)) -> Result<Settings, SettingsError> {
    update_and_notify(path, change, |_| {})
}

/// Publish a committed preference to other windows before a second writer
/// takes the file lock. The callback must not perform I/O or reenter settings.
pub fn update_and_notify(
    path: &Path,
    change: impl FnOnce(&mut Settings),
    committed: impl FnOnce(&Settings),
) -> Result<Settings, SettingsError> {
    update_if_and_notify(
        path,
        |settings| {
            change(settings);
            true
        },
        committed,
    )
}

/// Check a proposed change under the same lock as its write. A rejected
/// change must leave the settings untouched and return false. In that case
/// return the current snapshot without replacing the file or notifying.
pub fn update_if_and_notify(
    path: &Path,
    change: impl FnOnce(&mut Settings) -> bool,
    committed: impl FnOnce(&Settings),
) -> Result<Settings, SettingsError> {
    let (path, _lock) = locked_settings_path(path);
    let mut settings = Settings::load(&path)?;
    settings.check_writable()?;
    if change(&mut settings) {
        settings.write(&path)?;
        committed(&settings);
    }
    Ok(settings)
}

/// [`update`] with a change that can fail. The file is not written then.
pub fn try_update<T, E: From<SettingsError>>(
    path: &Path,
    change: impl FnOnce(&mut Settings) -> Result<T, E>,
) -> Result<T, E> {
    let (path, _lock) = locked_settings_path(path);
    let mut settings = Settings::load(&path)?;
    settings.check_writable()?;
    let result = change(&mut settings)?;
    settings.write(&path)?;
    Ok(result)
}

/// The settings file: in ArcForge's folder in `config`, the system's folder
/// for the user's settings, or in `portable_home`, what the variable
/// [`PORTABLE_HOME`] holds. A folder there that is no full path is refused:
/// the settings of the user must not be changed instead. The desktop and the
/// command line both ask here, so they have the same settings.
pub fn location(
    config: Option<PathBuf>,
    portable_home: Option<&OsStr>,
) -> Result<Option<PathBuf>, String> {
    if let Some(portable_home) = portable_home {
        let portable_home = Path::new(portable_home);
        if portable_home.as_os_str().is_empty() || !portable_home.is_absolute() {
            return Err(format!("{PORTABLE_HOME} must be an absolute directory"));
        }
        return Ok(Some(portable_home.join(SETTINGS_FILE)));
    }
    Ok(config.map(|path| {
        path.join(crate::BuildVariant::CURRENT.application_name())
            .join(SETTINGS_FILE)
    }))
}

pub(crate) fn hex_encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        encoded.push(DIGITS[(byte >> 4) as usize] as char);
        encoded.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    encoded
}

pub(crate) fn hex_decode(encoded: &str, max_bytes: usize) -> Option<Vec<u8>> {
    if !encoded.len().is_multiple_of(2) || encoded.len() / 2 > max_bytes {
        return None;
    }
    fn digit(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }
    encoded
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?))
        .collect()
}

#[cfg(unix)]
pub(crate) fn encode_native_path(path: &Path) -> Value {
    use std::os::unix::ffi::OsStrExt;

    let mut value = Map::new();
    value.insert("encoding".into(), Value::from("unix-bytes-hex"));
    value.insert(
        "value".into(),
        Value::from(hex_encode(path.as_os_str().as_bytes())),
    );
    Value::Object(value)
}

#[cfg(unix)]
pub(crate) fn decode_native_path(value: &Value) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let value = value.as_object()?;
    (value.get("encoding")?.as_str()? == "unix-bytes-hex").then_some(())?;
    let bytes = hex_decode(value.get("value")?.as_str()?, MAX_FAVORITE_PATH_BYTES)?;
    Some(PathBuf::from(OsString::from_vec(bytes)))
}

#[cfg(windows)]
pub(crate) fn encode_native_path(path: &Path) -> Value {
    use std::os::windows::ffi::OsStrExt;

    let bytes: Vec<u8> = path
        .as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect();
    let mut value = Map::new();
    value.insert("encoding".into(), Value::from("windows-wide-le-hex"));
    value.insert("value".into(), Value::from(hex_encode(&bytes)));
    Value::Object(value)
}

#[cfg(windows)]
pub(crate) fn decode_native_path(value: &Value) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    let value = value.as_object()?;
    (value.get("encoding")?.as_str()? == "windows-wide-le-hex").then_some(())?;
    let bytes = hex_decode(
        value.get("value")?.as_str()?,
        MAX_FAVORITE_PATH_BYTES.saturating_mul(2),
    )?;
    let wide: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    (wide.len().saturating_mul(2) == bytes.len()).then_some(())?;
    Some(PathBuf::from(OsString::from_wide(&wide)))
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
    NewerVersion,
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
            Self::NewerVersion => {
                formatter.write_str("a newer version of ArcForge wrote these settings")
            }
        }
    }
}

impl std::error::Error for SettingsError {}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::archive::preset::{CreatePreset, Preset};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct Folder(PathBuf);

    #[test]
    fn preview_policy_keeps_only_the_normalized_extensions_and_distinguishes_empty() {
        let folder = Folder::new();
        let source = folder.0.join("settings.json");
        let policy = folder.0.join("group").join("policy.json");
        update(&source, |settings| {
            settings.set_relative_dates(true);
            settings.set_not_archives(&[".ZIP".into(), "cbz".into(), "CBZ".into()]);
        })
        .unwrap();
        preview_policy::project(&source, || None, &policy).unwrap();
        let shared = Settings::load(&policy).unwrap();
        assert_eq!(shared.not_archives(), ["zip", "cbz"]);
        assert_eq!(
            shared.values.len(),
            2,
            "only the policy and schema are shared"
        );
        assert!(!shared.relative_dates());

        update(&source, |settings| settings.set_not_archives(&[])).unwrap();
        preview_policy::project(&source, || None, &policy).unwrap();
        assert!(Settings::load(&policy).unwrap().not_archives().is_empty());

        update(&source, Settings::reset_owned).unwrap();
        preview_policy::project(&source, || None, &policy).unwrap();
        assert_eq!(
            Settings::load(&policy).unwrap().not_archives(),
            DEFAULT_NOT_ARCHIVES
        );
        assert_eq!(
            preview_policy::level_in(&Settings::load(&policy).unwrap()),
            None
        );

        // An old file did not distinguish a trial from a permanent purchase.
        let mut legacy = Settings::default();
        legacy
            .values
            .insert("level".into(), serde_json::json!("ultimate"));
        assert_eq!(preview_policy::level_in(&legacy), None);
        // The level is shared as well, and is gone again in a variant without one.
        for level in crate::Level::ALL {
            preview_policy::project(
                &source,
                || {
                    Some(crate::level::StoreAccess {
                        owned: level,
                        trial_until: None,
                    })
                },
                &policy,
            )
            .unwrap();
            let shared = Settings::load(&policy).unwrap();
            assert_eq!(preview_policy::level_in(&shared), Some(level));
            assert_eq!(shared.not_archives(), DEFAULT_NOT_ARCHIVES);
        }
        preview_policy::project(&source, || None, &policy).unwrap();
        assert_eq!(
            preview_policy::level_in(&Settings::load(&policy).unwrap()),
            None
        );
    }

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

    #[cfg(unix)]
    #[test]
    fn settings_with_recent_paths_stay_private_across_saves() {
        use std::os::unix::fs::PermissionsExt as _;

        let directory = Folder::new();
        let file = directory.0.join("settings.json");
        std::fs::write(&file, b"{}").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        update(&file, |settings| {
            settings.update_recent_archives(&RecentArchiveChange::Opened(
                directory.0.join("private.zip"),
            ));
        })
        .unwrap();
        let mode = || std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(), 0o600);
        update(&file, |settings| settings.set_show_hidden_files(true)).unwrap();
        assert_eq!(mode(), 0o600);
    }

    #[test]
    fn the_location_is_per_user_unless_an_absolute_portable_home_is_given() {
        let base = std::env::current_dir().unwrap();
        let profile = base.join("profile");
        assert_eq!(
            location(Some(profile.clone()), None).unwrap(),
            Some(profile.join("ArcForge/settings.json"))
        );
        let portable = base.join("portable");
        assert_eq!(
            location(Some(profile), Some(portable.as_os_str())).unwrap(),
            Some(portable.join("settings.json"))
        );
        for wrong in ["relative", ""] {
            assert!(location(None, Some(OsStr::new(wrong))).is_err(), "{wrong}");
        }
        assert_eq!(location(None, None).unwrap(), None);
    }

    #[test]
    fn changes_at_the_same_moment_are_all_kept() {
        let folder = Folder::new();
        let path = folder.0.join("new/settings.json");
        let add = |name: String| {
            try_update(&path, |settings| {
                let mut presets = settings.presets();
                let preset = Preset::Create(CreatePreset::default());
                presets.add(&name, preset).unwrap();
                settings.set_presets(&presets);
                Ok::<_, SettingsError>(())
            })
            .unwrap();
        };
        std::thread::scope(|scope| {
            for window in 0..4 {
                scope.spawn(move || (0..10).for_each(|item| add(format!("{window}-{item}"))));
            }
        });
        let saved = Settings::load(&path).unwrap().presets();
        assert_eq!(saved.items().len(), 40);
    }

    #[test]
    fn a_change_that_fails_leaves_the_file_as_it_was() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        update(&path, |settings| settings.set_show_hidden_files(true)).unwrap();
        let before = fs::read(&path).unwrap();
        let failed = try_update(&path, |settings| {
            settings.set_show_hidden_files(false);
            Err::<(), _>(SettingsError::Invalid("no".into()))
        });
        assert!(failed.is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn no_saved_zip_write_profile_has_no_limits_and_a_saved_choice_stays() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        let fresh = Settings::load(&path).unwrap();
        assert_eq!(fresh.zip_write_profile(), ZipWriteProfile::NoLimits);
        let limits = fresh.zip_write_profile().limits();
        let unlimited = StreamLimits::user_started();
        assert_eq!(limits.max_entries, unlimited.max_entries);
        assert_eq!(limits.max_entry_bytes, unlimited.max_entry_bytes);
        assert_eq!(limits.max_total_bytes, unlimited.max_total_bytes);
        assert_eq!(limits.max_read_bytes, unlimited.max_read_bytes);
        assert_eq!(limits.operation_timeout, unlimited.operation_timeout);
        // A file an earlier version wrote names the user's own choice.
        for (saved, profile) in [
            ("standard", ZipWriteProfile::Standard),
            ("large_archives", ZipWriteProfile::LargeArchives),
            ("no_limits", ZipWriteProfile::NoLimits),
        ] {
            fs::write(&path, format!(r#"{{"zip_write_profile":"{saved}"}}"#)).unwrap();
            assert_eq!(Settings::load(&path).unwrap().zip_write_profile(), profile);
        }
        for profile in ZipWriteProfile::ALL {
            let saved = update(&path, |settings| settings.set_zip_write_profile(profile)).unwrap();
            assert_eq!(saved.zip_write_profile(), profile);
            assert_eq!(Settings::load(&path).unwrap().zip_write_profile(), profile);
        }
        // Reset Settings goes back to the default.
        let reset = update(&path, Settings::reset_owned).unwrap();
        assert_eq!(reset.zip_write_profile(), ZipWriteProfile::NoLimits);
        let values: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(values.get("zip_write_profile").is_none());
    }

    #[test]
    fn the_macos_metadata_choice_is_kept_and_defaults_to_the_system() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        let fresh = Settings::load(&path).unwrap();
        assert_eq!(fresh.apple_double(), AppleDoublePolicy::default());
        for &policy in AppleDoublePolicy::AVAILABLE {
            let saved = update(&path, |settings| settings.set_apple_double(policy)).unwrap();
            assert_eq!(saved.apple_double(), policy);
            assert_eq!(Settings::load(&path).unwrap().apple_double(), policy);
        }
        let values: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(values["apple_double"], "skip");
        // A newer version's value, or Apply from a Mac on another system,
        // is the default here and stays in the file.
        for saved in ["future", "apply"] {
            fs::write(&path, format!(r#"{{"apple_double":"{saved}"}}"#)).unwrap();
            let settings =
                update(&path, |settings| settings.set_appearance(Appearance::Dark)).unwrap();
            let expected = AppleDoublePolicy::from_key(saved)
                .filter(|policy| policy.is_available())
                .unwrap_or_default();
            assert_eq!(settings.apple_double(), expected);
            let values: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(values["apple_double"], saved);
        }
        let reset = update(&path, Settings::reset_owned).unwrap();
        assert_eq!(reset.apple_double(), AppleDoublePolicy::default());
        let values: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(values.get("apple_double").is_none());
    }

    /// Ask is for a host that can ask (#1108). An extraction only knows the
    /// choices, so the word for Ask is none of them, and where nobody can be
    /// asked it is the default of the system.
    #[test]
    fn asking_about_macos_metadata_is_a_setting_and_no_way_to_extract() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        fs::write(&path, br#"{"apple_double":"ask"}"#).unwrap();
        let settings = Settings::load(&path).unwrap();
        assert_eq!(settings.apple_double(), AppleDoublePolicy::Ask);
        assert_eq!(AppleDoubleChoice::from_key("ask"), None);
        assert_eq!(
            settings.apple_double().without_asking(),
            AppleDoubleChoice::default()
        );
        for &choice in AppleDoubleChoice::AVAILABLE {
            let policy = AppleDoublePolicy::Always(choice);
            assert!(policy.is_available());
            assert_eq!(policy.without_asking(), choice);
        }
        assert_eq!(
            AppleDoublePolicy::AVAILABLE.len(),
            AppleDoubleChoice::AVAILABLE.len() + 1
        );
    }

    /// The choice saved while it covered only TAR (#549) is the choice for
    /// every format: the same value under the new key, the old key gone.
    #[test]
    fn the_tar_only_choice_migrates_unchanged() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        for saved in ["keep", "skip", "apply", "future"] {
            fs::write(
                &path,
                format!(r#"{{"tar_apple_double":"{saved}","other":1}}"#),
            )
            .unwrap();
            let expected = AppleDoublePolicy::from_key(saved)
                .filter(|policy| policy.is_available())
                .unwrap_or_default();
            assert_eq!(Settings::load(&path).unwrap().apple_double(), expected);
            let settings =
                update(&path, |settings| settings.set_appearance(Appearance::Dark)).unwrap();
            assert_eq!(settings.apple_double(), expected);
            let values: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(values["apple_double"], saved);
            assert!(values.get("tar_apple_double").is_none());
            assert_eq!(values["other"], 1);
        }
        // A value under the new key wins over a stale old one.
        fs::write(
            &path,
            br#"{"tar_apple_double":"keep","apple_double":"skip"}"#,
        )
        .unwrap();
        assert_eq!(
            Settings::load(&path).unwrap().apple_double(),
            AppleDoublePolicy::Always(AppleDoubleChoice::Skip)
        );
        // Reset removes both.
        fs::write(&path, br#"{"tar_apple_double":"keep"}"#).unwrap();
        update(&path, Settings::reset_owned).unwrap();
        let values: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(values.get("tar_apple_double").is_none());
        assert!(values.get("apple_double").is_none());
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
        // The staged copy was renamed. The lock stays for the next change.
        assert_eq!(names(&folder.0), ["ArcForge"]);
        assert_eq!(
            names(&folder.0.join("ArcForge")),
            ["settings.json", "settings.lock"]
        );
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
    fn favorite_places_round_trip_in_order_and_keep_native_paths_separate_from_labels() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        let places = vec![
            FavoritePlace {
                path: folder.0.join("One"),
                label: "First place".into(),
            },
            FavoritePlace {
                path: folder.0.join("Two"),
                label: "Second place".into(),
            },
        ];
        update(&path, |settings| settings.set_favorite_places(&places)).unwrap();
        let restored = Settings::load(&path).unwrap();
        assert_eq!(restored.favorite_places(), places);
        assert_eq!(restored.schema_version(), CURRENT_SETTINGS_VERSION);
        let json = fs::read_to_string(path).unwrap();
        assert!(!json.contains(&folder.0.to_string_lossy().to_string()));
        assert!(json.contains("First place"));
    }

    #[cfg(unix)]
    #[test]
    fn favorite_places_round_trip_non_utf8_paths_without_loss() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        let folder = Folder::new();
        let settings_path = folder.0.join("settings.json");
        let native = folder
            .0
            .join(OsString::from_vec(vec![b'n', b'o', b'n', 0x80]));
        let places = vec![FavoritePlace {
            path: native,
            label: "Native name".into(),
        }];
        update(&settings_path, |settings| {
            settings.set_favorite_places(&places)
        })
        .unwrap();
        assert_eq!(
            Settings::load(&settings_path).unwrap().favorite_places(),
            places
        );
    }

    #[test]
    fn malformed_duplicate_and_foreign_favorite_paths_are_ignored_independently() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        let mut settings = Settings::default();
        let valid = FavoritePlace {
            path: folder.0.join("valid"),
            label: "Valid".into(),
        };
        settings.set_favorite_places(&[valid.clone(), valid.clone()]);
        settings.save(&path).unwrap();
        let mut json: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let items = json[FAVORITE_PLACES].as_array_mut().unwrap();
        items.push(serde_json::json!({
            "label": "Foreign",
            "path": {"encoding": "another-platform", "value": "00"}
        }));
        items.push(serde_json::json!({
            "label": "Broken",
            "path": {"encoding": if cfg!(windows) { "windows-wide-le-hex" } else { "unix-bytes-hex" }, "value": "xyz"}
        }));
        fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
        assert_eq!(Settings::load(&path).unwrap().favorite_places(), [valid]);
    }

    #[test]
    fn pane_sizes_restore_only_with_valid_bounded_values() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        let sizes = PaneSizes {
            favorites: 241.4,
            inspector: 389.6,
        };
        update(&path, |settings| settings.set_pane_sizes(sizes)).unwrap();
        assert_eq!(
            Settings::load(&path).unwrap().pane_sizes(),
            Some(PaneSizes {
                favorites: 241.0,
                inspector: 390.0,
            })
        );
        for invalid in [
            r#"{"favorites":79,"inspector":390}"#,
            r#"{"favorites":241,"inspector":5000}"#,
            r#"{"favorites":"wide","inspector":390}"#,
        ] {
            fs::write(&path, format!(r#"{{"pane_sizes":{invalid}}}"#)).unwrap();
            assert_eq!(Settings::load(&path).unwrap().pane_sizes(), None);
        }
    }

    #[test]
    fn saving_migrates_an_unversioned_file() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        fs::write(&path, br#"{"appearance":"dark","future":true}"#).unwrap();
        update(&path, |settings| settings.set_show_hidden_files(true)).unwrap();
        let migrated: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(migrated[SCHEMA_VERSION], CURRENT_SETTINGS_VERSION);
        assert_eq!(migrated["future"], true);
    }

    #[test]
    fn settings_from_a_newer_version_are_never_rewritten() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        let future = br#" {"schema_version":99, "appearance":"dark", "presets":{"new":true}} "#;
        fs::write(&path, future).unwrap();
        let loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.appearance(), Appearance::Dark);
        assert_eq!(loaded.presets(), Settings::default().presets());

        let result = update(&path, |settings| settings.set_show_hidden_files(true));
        assert_eq!(fs::read(&path).unwrap(), future);
        assert_eq!(result, Err(SettingsError::NewerVersion));

        let result = try_update::<(), SettingsError>(&path, |_| {
            panic!("a callback must not run when its changes cannot be saved")
        });
        assert_eq!(result, Err(SettingsError::NewerVersion));

        let result = Settings::default().save(&path);
        assert_eq!(fs::read(&path).unwrap(), future);
        assert_eq!(result, Err(SettingsError::NewerVersion));
    }

    #[test]
    fn display_extraction_and_activity_choices_survive_a_restart_and_a_reset() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        let state = |settings: &Settings| {
            (
                settings.size_units(),
                settings.relative_dates(),
                settings.leave_out_download_mark(),
                settings.activity_retention(),
                settings.not_archives(),
                settings.list_every_volume(),
            )
        };
        let defaults = state(&Settings::default());
        assert_eq!(defaults.0, SizeUnits::Binary);
        assert!(!defaults.1 && !defaults.2 && !defaults.5);
        assert_eq!(defaults.3, ActivityRetention::Last1000);
        assert_eq!(defaults.4, DEFAULT_NOT_ARCHIVES);

        update(&path, |settings| {
            settings.set_size_units(SizeUnits::Decimal);
            settings.set_relative_dates(true);
            settings.set_leave_out_download_mark(true);
            settings.set_activity_retention(ActivityRetention::Session);
            settings.set_not_archives(&extension_list("*.DOCX, cbz;.cbz  a/b"));
            settings.set_list_every_volume(true);
        })
        .unwrap();
        assert_eq!(
            state(&Settings::load(&path).unwrap()),
            (
                SizeUnits::Decimal,
                true,
                true,
                ActivityRetention::Session,
                vec!["docx".to_owned(), "cbz".to_owned()],
                true
            )
        );
        // An empty list is a choice; the default list is not stored.
        update(&path, |settings| settings.set_not_archives(&[])).unwrap();
        assert!(Settings::load(&path).unwrap().not_archives().is_empty());
        update(&path, |settings| settings.set_not_archives(&defaults.4)).unwrap();
        let stored = fs::read_to_string(&path).unwrap();
        assert!(!stored.contains(NOT_ARCHIVES), "{stored}");

        update(&path, Settings::reset_owned).unwrap();
        assert_eq!(state(&Settings::load(&path).unwrap()), defaults);
        // Values of another type fall back to the defaults.
        fs::write(
            &path,
            br#"{"size_units":7,"relative_dates":"yes","activity_retention":"forever","not_archives":"docx"}"#,
        )
        .unwrap();
        assert_eq!(state(&Settings::load(&path).unwrap()), defaults);
    }

    #[test]
    fn concurrency_is_bounded_across_restart_and_reset() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        for choice in JobConcurrency::ALL.into_iter().rev() {
            update(&path, |settings| settings.set_job_concurrency(choice)).unwrap();
            assert_eq!(Settings::load(&path).unwrap().job_concurrency(), choice);
        }
        update(&path, |settings| {
            settings.set_job_concurrency(JobConcurrency::Two)
        })
        .unwrap();
        update(&path, Settings::reset_owned).unwrap();
        assert_eq!(
            Settings::load(&path).unwrap().job_concurrency(),
            JobConcurrency::Automatic
        );
        for bad in ["-1", "0", "5", "257", "1.5", "true", r#""2""#, "null"] {
            fs::write(&path, format!(r#"{{"job_concurrency":{bad}}}"#)).unwrap();
            assert_eq!(
                Settings::load(&path).unwrap().job_concurrency(),
                JobConcurrency::Automatic,
                "{bad}"
            );
        }
    }

    #[test]
    fn reset_removes_only_owned_settings() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        fs::write(
            &path,
            br#"{"appearance":"dark","favorite_places":[],"desktop_toolbar":{"labels":"text"},"desktop_toolbar_visible":false,"extension":{"keep":true}}"#,
        )
        .unwrap();
        update(&path, Settings::reset_owned).unwrap();
        let reset: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(reset["extension"]["keep"], true);
        assert!(reset.get(APPEARANCE).is_none());
        assert!(reset.get(FAVORITE_PLACES).is_none());
        assert!(reset.get(DESKTOP_TOOLBAR).is_none());
        assert!(reset.get(DESKTOP_TOOLBAR_VISIBLE).is_none());
        assert!(Settings::load(&path).unwrap().desktop_toolbar_visible());
        assert_eq!(reset[SCHEMA_VERSION], CURRENT_SETTINGS_VERSION);
    }

    #[test]
    fn desktop_toolbar_drops_obsolete_items_when_saving_a_custom_layout() {
        let dir = Folder::new();
        let path = dir.0.join("settings.json");
        let original = serde_json::json!({
            "schema_version": CURRENT_SETTINGS_VERSION,
            "future": 42,
            "desktop_toolbar": {"labels": "text", "future_layout": true, "items": [
                {"id": "inspector", "visible": false, "future_item": true},
                {"id": "removed", "visible": true},
                {"id": "search", "visible": true},
                {"id": "inspector", "visible": true},
                {"id": "open", "visible": false},
            ]},
        });
        fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
        update(&path, |settings| {
            settings.set_desktop_toolbar_visible(false)
        })
        .unwrap();
        let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved[DESKTOP_TOOLBAR], original[DESKTOP_TOOLBAR]);
        let mut layout = Settings::load(&path).unwrap().desktop_toolbar();
        assert_eq!(layout.labels, ToolbarLabels::Text);
        assert_eq!(
            layout.items()[..4],
            [
                (ToolbarItem::Inspector, false),
                (ToolbarItem::Search, true),
                (ToolbarItem::Open, false),
                (ToolbarItem::Files, true),
            ]
        );
        layout.set_visible(ToolbarItem::Inspector, true);
        layout.swap(0, 1);
        layout.labels = ToolbarLabels::IconsAndText;
        update(&path, |settings| settings.set_desktop_toolbar(layout)).unwrap();
        assert_eq!(Settings::load(&path).unwrap().desktop_toolbar(), layout);
        let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["future"], 42);
        assert_eq!(saved[DESKTOP_TOOLBAR]["future_layout"], true);
        let items = saved[DESKTOP_TOOLBAR]["items"].as_array().unwrap();
        assert_eq!(items.len(), ToolbarItem::DEFAULT_ORDER.len());
        assert_eq!(items[1]["future_item"], true);
        assert!(!items.iter().any(|entry| entry["id"] == "removed"));
    }

    #[test]
    fn desktop_toolbar_changes_in_a_newer_settings_schema_are_in_memory() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        let schema = CURRENT_SETTINGS_VERSION + 1;
        let future_item =
            serde_json::json!({"id": "new_command", "visible": false, "new_option": 42});
        let values = serde_json::json!({
            "schema_version": schema,
            "desktop_toolbar": {"labels": "text", "items": [
                {"id": "open", "visible": false}, future_item,
            ]},
        });
        let bytes = serde_json::to_vec(&values).unwrap();
        fs::write(&path, &bytes).unwrap();
        let mut settings = Settings::load(&path).unwrap();
        let mut layout = settings.desktop_toolbar();
        assert_eq!(layout.items()[0], (ToolbarItem::Open, false));
        layout.labels = ToolbarLabels::Icons;
        settings.set_desktop_toolbar(layout);
        assert_eq!(settings.desktop_toolbar(), layout);
        assert_eq!(
            settings.values[DESKTOP_TOOLBAR]["items"]
                .as_array()
                .unwrap()
                .last(),
            Some(&future_item)
        );
        assert_eq!(settings.save(&path), Err(SettingsError::NewerVersion));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn panes_list_view_and_window_size_are_read_back_with_defaults() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        let settings = Settings::load(&path).unwrap();
        assert!(settings.favorites_visible());
        assert!(settings.inspector_visible());
        assert!(!settings.large_list_icons());
        assert_eq!(settings.archive_columns(), None);
        assert!(settings.auto_size_columns());
        assert_eq!(settings.archive_column_widths(), [0; ARCHIVE_COLUMN_SLOTS]);
        assert!(settings.archive_column_order().is_empty());
        assert!(!settings.folders_first());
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
            settings.set_large_list_icons(true);
            settings.set_archive_columns(0x31, false);
            let mut widths = [0; ARCHIVE_COLUMN_SLOTS];
            widths[0] = 192;
            widths[5] = 80;
            settings.set_archive_column_widths(widths);
            settings.set_archive_column_order(&[0, 5, 1]);
            settings.set_folders_first(true);
            settings.set_list_view(ListView::List);
            settings.set_window_size(size);
        })
        .unwrap();
        let settings = Settings::load(&path).unwrap();
        assert!(!settings.favorites_visible());
        assert!(!settings.inspector_visible());
        assert!(settings.large_list_icons());
        assert_eq!(settings.archive_columns(), Some(0x31));
        assert!(!settings.auto_size_columns());
        assert_eq!(settings.archive_column_widths()[0], 192);
        assert_eq!(settings.archive_column_widths()[5], 80);
        assert_eq!(settings.archive_column_order(), [0, 5, 1]);
        assert!(settings.folders_first());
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
                format!(r#"{{"window": {window}, "list_view": "unknown_layout"}}"#),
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
    fn saving_keeps_unknown_keys_in_a_supported_schema() {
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
    fn retargeting_the_settings_link_does_not_change_the_checked_file() {
        let folder = Folder::new();
        let current = folder.0.join("current.json");
        let newer = folder.0.join("newer.json");
        let link = folder.0.join("settings.json");
        let future = br#" {"schema_version":99, "appearance":"dark"} "#;
        fs::write(&current, b"{}").unwrap();
        fs::write(&newer, future).unwrap();
        std::os::unix::fs::symlink(&current, &link).unwrap();

        update(&link, |settings| {
            settings.set_show_hidden_files(true);
            fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(&newer, &link).unwrap();
        })
        .unwrap();

        assert_eq!(fs::read(&link).unwrap(), future);
        assert!(Settings::load(&current).unwrap().show_hidden_files());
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
        assert_eq!(
            names(target.parent().unwrap()),
            ["settings.json", "settings.lock"]
        );
    }

    #[test]
    fn an_unreadable_file_is_reported_and_left_unchanged() {
        let folder = Folder::new();
        let path = folder.0.join("settings.json");
        for (bytes, expected) in [
            (b"[1, 2]".to_vec(), "not a JSON object"),
            (b"{\"appearance\": ".to_vec(), "EOF"),
            (
                b"{\"presets\": {\"a\": 1}}".to_vec(),
                "“presets” is not a list",
            ),
            (b"{\"filters\": null}".to_vec(), "“filters” is not a list"),
            (vec![b' '; MAX_SETTINGS_BYTES as usize + 1], "larger than"),
        ] {
            fs::write(&path, &bytes).unwrap();
            let error = update(&path, |settings| settings.set_appearance(Appearance::Dark))
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{error}");
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        assert_eq!(names(&folder.0), ["settings.json", "settings.lock"]);
    }
}
