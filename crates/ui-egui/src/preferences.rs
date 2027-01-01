//! Choices the user makes in menus, kept in the settings file between
//! launches: the appearance, whether Favorites show hidden files, which
//! panes are shown, the list view, ZIP write limits, the macOS metadata in
//! archives and, outside macOS, the window size.
//!
//! The file is read once at startup, before the first frame. Later changes
//! are written on a thread of their own, so the UI never waits for the disk.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::task::{Context as TaskContext, Poll, Waker};
use std::time::{Duration, Instant};

use arcforge_core::access::RecentArchiveBookmark;
use arcforge_core::activity::ActivityRetention;
use arcforge_core::archive::credentials::{CredentialId, CredentialKey, RememberedPasswords};
use arcforge_core::archive::preset::{CreatePreset, PasswordPolicy, Preset, PresetKind};
use arcforge_core::archive::{AppleDoubleChoice, ArchiveError, FilterRules, escape_display};
use arcforge_core::jobs::JobConcurrency;
#[cfg(not(target_os = "macos"))]
use arcforge_core::settings::update_and_notify as update_settings;
#[cfg(target_os = "macos")]
use arcforge_core::settings::update_if_and_notify as update_settings;
use arcforge_core::settings::{
    self, ARCHIVE_COLUMN_SLOTS, Appearance, AppleDoublePolicy, DesktopToolbar, FavoritePlace,
    PaneSizes, Settings, SizeUnits, WindowSize, ZipWriteProfile,
    saved::{Saved, SavedList},
};
use arcforge_core::{Edition, EditionFeature};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};

use super::jobs::ViewMode;
use super::new_archive::platform_case;
use super::{ArchiveWorkspace, PickerRepaint};

/// How long quitting waits for a choice made just before to be written.
/// Tests read the file right after the workspace is dropped, and a loaded
/// machine can take longer than 2 seconds to write it (#704). The wait ends
/// as soon as the worker is done, so the longer limit costs nothing there.
pub(super) const SAVE_ON_EXIT: Duration = if cfg!(test) {
    Duration::from_secs(60)
} else {
    Duration::from_secs(2)
};

/// Only hold this lock while reading or publishing a choice. The UI can
/// keep changing the viewer while a different window waits for the file.
#[cfg(target_os = "macos")]
pub(super) struct PreviewChoice(std::sync::Mutex<(u64, bool)>);

#[cfg(target_os = "macos")]
impl PreviewChoice {
    pub(super) fn new() -> Self {
        Self(std::sync::Mutex::new((0, true)))
    }

    fn snapshot(&self) -> (u64, bool) {
        *self.0.lock().expect("preview choice")
    }

    pub(super) fn choose(&self, value: bool) {
        let mut current = self.0.lock().expect("preview choice");
        *current = (current.0.wrapping_add(1), value);
    }

    fn apply_reset(&self, revision: u64, value: bool) {
        let mut current = self.0.lock().expect("preview choice");
        if current.0 == revision {
            *current = (revision.wrapping_add(1), value);
        }
    }
}

/// A separate revision from the table rows. A new report never
/// supersedes a choice, but another document's later edit does.
#[cfg(target_os = "macos")]
#[derive(Default)]
pub(super) struct RetentionChoice(std::sync::Mutex<(u64, ActivityRetention)>);

#[cfg(target_os = "macos")]
impl RetentionChoice {
    fn snapshot(&self) -> (u64, ActivityRetention) {
        *self.0.lock().expect("activity retention")
    }

    pub(super) fn choose(&self, value: ActivityRetention) {
        let mut current = self.0.lock().expect("activity retention");
        *current = (current.0.wrapping_add(1), value);
    }

    fn reset_if_current(&self, revision: u64) {
        let mut current = self.0.lock().expect("activity retention");
        if current.0 == revision {
            current.1 = ActivityRetention::default();
        }
    }
}

/// One choice to save.
pub(super) enum Change {
    Appearance(Appearance),
    ShowHiddenFiles(bool),
    #[cfg(target_os = "macos")]
    UseSystemViewerForPreviews(bool),
    #[cfg(target_os = "macos")]
    OpenArchivesAsFolders(bool),
    Panes {
        favorites: bool,
        inspector: bool,
    },
    ListView(ViewMode),
    LargeListIcons(bool),
    ArchiveColumns {
        mask: u16,
        auto_size: bool,
        widths: [u16; ARCHIVE_COLUMN_SLOTS],
        order: Vec<u8>,
    },
    FoldersFirst(bool),
    ExtractionOptions(bool),
    NewArchiveSteps(bool),
    ZipWriteProfile(ZipWriteProfile),
    /// What the next New Archive starts with.
    LastNewArchive(Box<CreatePreset>),
    AppleDouble(AppleDoublePolicy),
    Window(WindowSize),
    Favorites(Vec<FavoritePlace>),
    RecentArchive {
        change: super::RecentArchiveChange,
        bookmark: Option<RecentArchiveBookmark>,
    },
    PaneSizes(PaneSizes),
    DesktopToolbar(DesktopToolbar),
    DesktopToolbarVisible(bool),
    PreferredEditor {
        extension: String,
        id: Option<String>,
    },
    SizeUnits(SizeUnits),
    RelativeDates(bool),
    LeaveOutDownloadMark(bool),
    JobConcurrency(JobConcurrency),
    ActivityRetention(ActivityRetention),
    NotArchives(Arc<Vec<String>>),
    ListEveryVolume(bool),
    Filter(FilterChange),
    Preset(PresetChange),
    /// Reset what this edition shows in Settings.
    ResetOwned {
        edition: Edition,
        #[cfg(target_os = "macos")]
        viewer_revision: u64,
        #[cfg(target_os = "macos")]
        retention_revision: u64,
    },
    /// Nothing to save: the file is only read again, for what another
    /// window or the command line changed in it.
    Refresh,
}

/// One change of the saved filters (#47). As with a preset, the file may
/// have filters that another window saved since this one read it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum FilterChange {
    /// Save a new or a changed filter.
    Put {
        filter: Box<Saved<FilterRules>>,
        /// The filter a new one comes after.
        after: Option<String>,
    },
    Remove(String),
}

impl FilterChange {
    /// The change that brings the filter `id` of `list` into another list.
    pub(super) fn put(list: &SavedList<FilterRules>, id: &str) -> Option<Self> {
        let at = list.items().iter().position(|item| item.id == id)?;
        let after = at
            .checked_sub(1)
            .map(|before| list.items()[before].id.clone());
        Some(Self::Put {
            filter: Box::new(list.items()[at].clone()),
            after,
        })
    }

    fn apply(&self, settings: &mut Settings) {
        let mut filters: SavedList<FilterRules> = settings.saved();
        match self {
            Self::Put { filter, after } => {
                // A full list: the next read of the file shows it.
                if filters.put((**filter).clone(), after.as_deref()).is_err() {
                    return;
                }
            }
            Self::Remove(id) => {
                filters.remove(id);
            }
        }
        settings.set_saved(&filters);
    }
}

/// One change of the saved presets (#48). It names the preset it is about,
/// so it can be applied to the window's copy and to the file, where the
/// command line may have changed another one.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum PresetChange {
    #[cfg(target_os = "macos")]
    Edit(Box<PresetEdit>),
    #[cfg(target_os = "macos")]
    Import(Arc<[Saved<Preset>]>),
    /// Save a new or a changed preset.
    Put {
        preset: Box<Saved<Preset>>,
        /// The preset a new one comes after.
        after: Option<String>,
        /// The user approved the programs it has now.
        approved: bool,
        /// A new credential to remove if this save cannot reference it.
        fresh_password: Option<CredentialId>,
    },
    Remove(String),
    Default(PresetKind, Option<String>),
    /// Show the preset in the Drop Bar of an empty window, or not (#103).
    DropBar(String, bool),
}

/// The editor saves its own choices in one settings transaction. Edits to
/// another preset or to the other default still come from the current file.
#[cfg(target_os = "macos")]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PresetEdit {
    pub(crate) original: Option<Saved<Preset>>,
    pub(crate) item: Saved<Preset>,
    pub(crate) default: Option<bool>,
    pub(crate) drop_bar: Option<bool>,
    pub(crate) approval: Option<bool>,
    pub(crate) fresh_password: Option<CredentialId>,
}

#[cfg(target_os = "macos")]
impl PresetEdit {
    pub(crate) fn apply(&self, settings: &mut Settings) -> bool {
        let id = &self.item.id;
        let mut list = settings.presets();
        if list.get(id) != self.original.as_ref()
            || list.put(self.item.clone(), None).is_err()
            || list.get(id) != Some(&self.item)
        {
            return false;
        }
        let Ok(value) = &self.item.value else {
            return false;
        };
        let mut next = settings.clone();
        next.set_presets(&list);
        match self.approval {
            Some(true) => next.approve_preset_programs(id),
            Some(false) => next.revoke_preset_programs(id),
            None => {}
        }
        if let Some(on) = self.default {
            if on {
                if next.set_default_preset(id).is_err() {
                    return false;
                }
            } else if next.default_preset_id(value.kind()) == Some(id.as_str()) {
                next.clear_default_preset(value.kind());
            }
        }
        if let Some(on) = self.drop_bar
            && next.set_in_drop_bar(id, on).is_err()
        {
            return false;
        }
        *settings = next;
        true
    }
}

/// A competing writer can take one of the reviewed names or fill the
/// remaining slots. Install only the exact list the user confirmed.
#[cfg(target_os = "macos")]
fn insert_import(settings: &mut Settings, items: &[Saved<Preset>]) -> bool {
    let mut list = settings.presets();
    for item in items {
        if list.get(&item.id).is_some()
            || list.put(item.clone(), None).is_err()
            || list.get(&item.id) != Some(item)
        {
            return false;
        }
    }
    settings.set_presets(&list);
    for item in items {
        settings.revoke_preset_programs(&item.id);
    }
    true
}

impl PresetChange {
    fn apply(&self, settings: &mut Settings) {
        match self {
            #[cfg(target_os = "macos")]
            Self::Edit(edit) => {
                edit.apply(settings);
            }
            #[cfg(target_os = "macos")]
            Self::Import(items) => {
                insert_import(settings, items);
            }
            Self::Put {
                preset,
                after,
                approved,
                ..
            } => {
                let mut presets = settings.presets();
                // A full list: the next read of the file shows it.
                if presets.put((**preset).clone(), after.as_deref()).is_err() {
                    return;
                }
                settings.set_presets(&presets);
                if *approved {
                    settings.approve_preset_programs(&preset.id);
                }
            }
            Self::Remove(id) => {
                let _ = settings.remove_preset(id);
            }
            Self::Default(kind, id) => match id {
                Some(id) => {
                    let _ = settings.set_default_preset(id);
                }
                None => settings.clear_default_preset(*kind),
            },
            Self::DropBar(id, on) => {
                let _ = settings.set_in_drop_bar(id, *on);
            }
        }
    }
}

impl Change {
    fn fresh_password(&self) -> Option<&CredentialId> {
        match self {
            #[cfg(target_os = "macos")]
            Self::Preset(PresetChange::Edit(edit)) => edit.fresh_password.as_ref(),
            Self::Preset(PresetChange::Put { fresh_password, .. }) => fresh_password.as_ref(),
            _ => None,
        }
    }

    fn apply(&self, settings: &mut Settings) {
        match self {
            Self::Appearance(appearance) => settings.set_appearance(*appearance),
            Self::ShowHiddenFiles(show) => settings.set_show_hidden_files(*show),
            #[cfg(target_os = "macos")]
            Self::UseSystemViewerForPreviews(use_system) => {
                settings.set_use_system_viewer_for_previews(*use_system);
            }
            #[cfg(target_os = "macos")]
            Self::OpenArchivesAsFolders(folders) => {
                settings.set_opens_archives_as_folders(*folders);
            }
            Self::Panes {
                favorites,
                inspector,
            } => {
                settings.set_favorites_visible(*favorites);
                settings.set_inspector_visible(*inspector);
            }
            Self::ListView(mode) => settings.set_list_view(*mode),
            Self::LargeListIcons(value) => settings.set_large_list_icons(*value),
            Self::ArchiveColumns {
                mask,
                auto_size,
                widths,
                order,
            } => {
                settings.set_archive_columns(*mask, *auto_size);
                settings.set_archive_column_widths(*widths);
                settings.set_archive_column_order(order);
            }
            Self::FoldersFirst(value) => settings.set_folders_first(*value),
            Self::ExtractionOptions(expanded) => settings.set_extraction_options(*expanded),
            Self::NewArchiveSteps(steps) => settings.set_new_archive_steps(*steps),
            Self::ZipWriteProfile(profile) => settings.set_zip_write_profile(*profile),
            Self::LastNewArchive(choices) => settings.set_last_new_archive((**choices).clone()),
            Self::AppleDouble(policy) => settings.set_apple_double(*policy),
            Self::Window(size) => settings.set_window_size(*size),
            Self::Favorites(places) => settings.set_favorite_places(places),
            Self::RecentArchive { change, bookmark } => {
                settings.update_recent_archives(change);
                if let (super::RecentArchiveChange::Opened(path), Some(bookmark)) =
                    (change, bookmark)
                {
                    settings.remember_recent_archive_bookmark(path, bookmark);
                }
            }
            Self::PaneSizes(sizes) => settings.set_pane_sizes(*sizes),
            Self::DesktopToolbar(layout) => settings.set_desktop_toolbar(*layout),
            Self::DesktopToolbarVisible(visible) => settings.set_desktop_toolbar_visible(*visible),
            Self::PreferredEditor { extension, id } => {
                settings.set_preferred_editor(extension, id.as_deref());
            }
            Self::SizeUnits(units) => settings.set_size_units(*units),
            Self::RelativeDates(relative) => settings.set_relative_dates(*relative),
            Self::LeaveOutDownloadMark(leave_out) => {
                settings.set_leave_out_download_mark(*leave_out);
            }
            Self::JobConcurrency(choice) => settings.set_job_concurrency(*choice),
            Self::ActivityRetention(retention) => settings.set_activity_retention(*retention),
            Self::NotArchives(list) => settings.set_not_archives(list),
            Self::ListEveryVolume(every) => settings.set_list_every_volume(*every),
            Self::Filter(change) => change.apply(settings),
            Self::Preset(change) => change.apply(settings),
            #[cfg(target_os = "macos")]
            Self::ResetOwned { edition, .. } => settings.reset_preferences_in(*edition),
            #[cfg(not(target_os = "macos"))]
            Self::ResetOwned { edition } => settings.reset_owned_in(*edition),
            Self::Refresh => {}
        }
    }

    #[cfg(target_os = "macos")]
    fn changes_preview_viewer(&self) -> bool {
        matches!(
            self,
            Self::UseSystemViewerForPreviews(_) | Self::ResetOwned { .. }
        )
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Appearance(_) => "appearance",
            Self::ShowHiddenFiles(_) => "hidden files choice",
            #[cfg(target_os = "macos")]
            Self::UseSystemViewerForPreviews(_) => "preview viewer choice",
            #[cfg(target_os = "macos")]
            Self::OpenArchivesAsFolders(_) => "choice for archives from Finder",
            Self::Panes { .. } => "pane layout",
            Self::ListView(_) => "list view",
            Self::LargeListIcons(_) => "list icon size",
            Self::ArchiveColumns { .. } => "archive columns",
            Self::FoldersFirst(_) => "folder ordering",
            Self::ExtractionOptions(_) => "Extraction options",
            Self::NewArchiveSteps(_) => "New Archive window",
            Self::ZipWriteProfile(_) => "ZIP write limits",
            Self::LastNewArchive(_) => "choices for new archives",
            Self::AppleDouble(_) => "choice for macOS metadata in archives",
            Self::Window(_) => "window size",
            Self::Favorites(_) => "Favorites",
            Self::RecentArchive { .. } => "recent archives",
            Self::PaneSizes(_) => "pane sizes",
            Self::DesktopToolbar(_) => "toolbar layout",
            Self::DesktopToolbarVisible(_) => "toolbar visibility",
            Self::PreferredEditor { .. } => "preferred editor",
            Self::SizeUnits(_) => "size units",
            Self::RelativeDates(_) => "date format",
            Self::LeaveOutDownloadMark(_) => "choice for the download mark",
            Self::JobConcurrency(_) => "number of concurrent operations",
            Self::ActivityRetention(_) => "size of the activity log",
            Self::NotArchives(_) => "list of files that are not archives",
            Self::ListEveryVolume(_) => "choice for volumes in Files",
            Self::Filter(_) => "saved filter",
            Self::Preset(_) => "preset",
            Self::ResetOwned { .. } => "workspace settings",
            Self::Refresh => "list of presets",
        }
    }
}

// Keep the secret separate from the clonable settings change. The same
// worker owns the Keychain write and the settings update through shutdown.
#[cfg(target_os = "macos")]
struct SettingsWrite(Change, Option<arcforge_core::archive::ArchivePassword>);

#[cfg(not(target_os = "macos"))]
type SettingsWrite = Change;

#[cfg(target_os = "macos")]
impl SettingsWrite {
    fn prepare(self, store: Option<&RememberedPasswords>, warning: &mut Option<String>) -> Change {
        let Self(change, password) = self;
        let Some(password) = password else {
            return change;
        };
        if let (Some(store), Some(id)) = (store, change.fresh_password())
            && store
                .remember(&CredentialKey::for_preset(id), &password)
                .is_ok()
        {
            return change;
        }
        *warning = Some(
            "Keychain could not remember this password. ArcForge kept the saved presets.".into(),
        );
        Change::Refresh
    }
}

/// Saves choices in the order they were made. Choices made while a save
/// runs are written together by the next one.
pub(super) struct SettingsSaver {
    changes: mpsc::Sender<SettingsWrite>,
    /// What the file has after a save, and how many changes were in it.
    results: mpsc::Receiver<(usize, SaveReport)>,
    /// Changes sent and not reported yet.
    waiting: usize,
}

struct SaveReport {
    #[cfg(target_os = "macos")]
    imported: Option<bool>,
    #[cfg(target_os = "macos")]
    preset_conflict: bool,
    result: Result<Settings, SaveFailure>,
    #[cfg(target_os = "macos")]
    reset: bool,
    credential_warning: Option<String>,
    #[cfg(target_os = "macos")]
    preview_warning: Option<String>,
    forgotten_passwords: Vec<CredentialId>,
}

enum SaveFailure {
    NewerVersion,
    Other(String),
}

impl SaveFailure {
    fn with_context(error: settings::SettingsError, context: impl FnOnce() -> String) -> Self {
        match error {
            settings::SettingsError::NewerVersion => Self::NewerVersion,
            other => Self::Other(format!("{}: {other}", context())),
        }
    }
}

impl SettingsSaver {
    fn start(
        path: PathBuf,
        context: egui::Context,
        credentials: Option<RememberedPasswords>,
        #[cfg(target_os = "macos")] use_system_viewer: Arc<PreviewChoice>,
        #[cfg(target_os = "macos")] retention_choice: Arc<RetentionChoice>,
    ) -> Result<Self, String> {
        let (changes, pending) = mpsc::channel::<SettingsWrite>();
        let (reply, results) = mpsc::channel();
        #[cfg(target_os = "macos")]
        let is_installed_settings = uses_installed_settings(&path);
        std::thread::Builder::new()
            .name("arcforge-settings".into())
            .spawn(move || {
                let mut newer_version = false;
                while let Ok(first) = pending.recv() {
                    let mut credential_warning = None;
                    let incoming = std::iter::once(first).chain(pending.try_iter());
                    #[cfg(target_os = "macos")]
                    let incoming = incoming.map(|write| write.prepare(credentials.as_ref(), &mut credential_warning));
                    let batch: Vec<Change> = incoming.collect();
                    let mut names: Vec<&str> = batch
                        .iter()
                        .filter(|change| !matches!(change, Change::Refresh))
                        .map(Change::name)
                        .collect();
                    names.dedup();
                    let mut old_presets = None;
                    #[cfg(target_os = "macos")]
                    let mut preset_conflict = false;
                    #[cfg(target_os = "macos")]
                    let mut imported = batch.iter().any(|change| matches!(change,Change::Preset(PresetChange::Import(_)))).then_some(false);
                    #[cfg(target_os = "macos")]
                    let reset = batch.iter().find_map(|change| match change {
                        Change::ResetOwned { viewer_revision, .. } => Some(*viewer_revision),
                        _ => None,
                    });
                    #[cfg(target_os = "macos")]
                    let reset_retention = batch.iter().find_map(|change| match change {
                        Change::ResetOwned { retention_revision, .. } => Some(*retention_revision),
                        _ => None,
                    });
                    let result = if newer_version {
                        Err(SaveFailure::NewerVersion)
                    } else if names.is_empty() {
                        Settings::load(&path).map_err(|error| {
                            SaveFailure::with_context(error, || {
                                "The presets could not be read".into()
                            })
                        })
                    } else {
                        update_settings(&path, |settings| {
                            if credentials.is_some()
                                && batch.iter().any(|change| {
                                    matches!(change, Change::Preset(_))
                                        || (cfg!(not(target_os = "macos")) && matches!(change, Change::ResetOwned { .. }))
                                })
                            {
                                old_presets = Some(settings.presets());
                            }
                            #[cfg(target_os = "macos")]
                            let mut write = false;
                            for change in &batch {
                                #[cfg(target_os = "macos")]
                                if let Change::Preset(PresetChange::Edit(edit)) = change {
                                    let applied = edit.apply(settings);
                                    write |= applied;
                                    preset_conflict |= !applied;
                                    continue;
                                }
                                #[cfg(target_os = "macos")]
                                if let Change::Preset(PresetChange::Import(items)) = change {
                                    let inserted = insert_import(settings, items);
                                    write |= inserted;
                                    imported = Some(inserted);
                                    continue;
                                }
                                #[cfg(target_os = "macos")]
                                if !matches!(change, Change::Refresh) {
                                    write = true;
                                }
                                change.apply(settings);
                            }
                            #[cfg(target_os = "macos")]
                            if batch.iter().any(Change::changes_preview_viewer) {
                                // Windows can acquire the file lock in a different order than
                                // their edits. Save the current choice inside that lock.
                                let (revision, use_system) = use_system_viewer.snapshot();
                                if reset != Some(revision) && use_system != settings.use_system_viewer_for_previews() {
                                    settings.set_use_system_viewer_for_previews(use_system);
                                }
                            }
                            #[cfg(target_os = "macos")]
                            if reset_retention.is_some() || batch.iter().any(|change| matches!(change, Change::ActivityRetention(_))) {
                                let (revision, current) = retention_choice.snapshot();
                                if reset_retention != Some(revision) {
                                    settings.set_activity_retention(current);
                                }
                            }
                            #[cfg(target_os = "macos")]
                            { write }
                        }, |_saved| {
                            #[cfg(target_os = "macos")]
                            if let Some(revision) = reset_retention {
                                retention_choice.reset_if_current(revision);
                            }
                            #[cfg(target_os = "macos")]
                            if let Some(revision) = reset {
                                use_system_viewer.apply_reset(revision, _saved.use_system_viewer_for_previews());
                            }
                        })
                        .map_err(|error| {
                            SaveFailure::with_context(error, || {
                                format!("The {} could not be saved", names.join(" and "))
                            })
                        })
                    };
                    newer_version |= match &result {
                        Ok(settings) => settings.uses_newer_schema(),
                        Err(SaveFailure::NewerVersion) => true,
                        Err(SaveFailure::Other(_)) => false,
                    };
                    let mut forgotten_passwords = Vec::new();
                    if let Some(store) = &credentials {
                        if let Some(old) = &old_presets
                            && result.is_ok()
                        {
                            credential_warning = forget_unused_preset_passwords(&path, old, store).or(credential_warning);
                        }
                        let mut fresh = batch.iter().filter_map(Change::fresh_password).peekable();
                        if fresh.peek().is_some() {
                            let saved = result.as_ref().ok().map(Settings::presets);
                            for id in fresh {
                                let superseded = saved.as_ref().is_some_and(|presets| {
                                    !presets.items().iter().any(|item| preset_credential(item) == Some(id))
                                });
                                #[cfg(target_os = "macos")]
                                let superseded = superseded || (result.is_err() && batch.iter().any(|change|
                                    matches!(change, Change::Preset(PresetChange::Edit(edit)) if edit.fresh_password.as_ref() == Some(id))
                                ));
                                if !newer_version && !superseded {
                                    continue;
                                }
                                match store.forget(&CredentialKey::for_preset(id)) {
                                    Ok(_) => forgotten_passwords.push(id.clone()),
                                    Err(error) => credential_warning = Some(format!("The unsaved preset password could not be removed: {error}")),
                                }
                            }
                        }
                    }
                    #[cfg(target_os = "macos")]
                    let preview_warning = if is_installed_settings
                        && !newer_version
                        && result.is_ok()
                        && batch.iter().any(|change| matches!(
                            change, Change::NotArchives(_) | Change::ResetOwned { .. } | Change::Refresh
                        ))
                    {
                        settings::preview_policy::publish(&path)
                            .err()
                            .map(|error| format!("The Quick Look settings could not be updated: {error}"))
                    } else {
                        None
                    };
                    let report = SaveReport {
                        #[cfg(target_os = "macos")]
                        imported,
                        #[cfg(target_os = "macos")]
                        preset_conflict,
                        result,
                        #[cfg(target_os = "macos")]
                        reset: reset.is_some(),
                        credential_warning,
                        #[cfg(target_os = "macos")]
                        preview_warning,
                        forgotten_passwords,
                    };
                    if reply.send((batch.len(), report)).is_err() {
                        return;
                    }
                    context.request_repaint();
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self {
            changes,
            results,
            waiting: 0,
        })
    }
}

fn preset_credential(item: &Saved<Preset>) -> Option<&CredentialId> {
    match item.value.as_ref().ok()?.password()? {
        PasswordPolicy::Stored(id) => Some(id),
        PasswordPolicy::None | PasswordPolicy::Ask => None,
    }
}

fn forget_unused_preset_passwords(
    path: &Path,
    old: &SavedList<Preset>,
    store: &RememberedPasswords,
) -> Option<String> {
    // The change is saved. Check again in case another window or version
    // changed the file before the old credentials could be retired.
    let settings = Settings::load(path).ok()?;
    if settings.uses_newer_schema() {
        return None;
    }
    let presets = settings.presets();
    if presets.items().iter().any(|item| item.value.is_err()) {
        return None;
    }
    let live: Vec<_> = presets
        .items()
        .iter()
        .filter_map(preset_credential)
        .collect();
    let mut retired = Vec::new();
    let mut warning = None;
    for id in old.items().iter().filter_map(preset_credential) {
        if !live.contains(&id) && !retired.contains(&id) {
            retired.push(id);
            if let Err(error) = store.forget(&CredentialKey::for_preset(id)) {
                warning = Some(format!(
                    "The old preset password could not be removed: {error}"
                ));
            }
        }
    }
    warning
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

#[cfg(all(test, target_os = "macos"))]
#[test]
fn macos_settings_reset_reports_publication_warnings_after_saving() {
    let (changes, _) = mpsc::channel();
    let (send, results) = mpsc::channel();
    let mut workspace = ArchiveWorkspace {
        appearance: Appearance::Dark,
        settings_saver: Some(SettingsSaver {
            changes,
            results,
            waiting: 1,
        }),
        reset_settings_dialog: Some(ResetSettingsDialog {
            alert: None,
            shown_edition: None,
            saving: Some(egui::Context::default()),
        }),
        ..Default::default()
    };
    assert!(
        send.send((
            1,
            SaveReport {
                imported: None,
                preset_conflict: false,
                result: Ok(Settings::default()),
                reset: true,
                credential_warning: Some("Keychain is locked.".into()),
                preview_warning: Some("Quick Look could not be updated.".into()),
                forgotten_passwords: Vec::new(),
            }
        ))
        .is_ok()
    );
    drop(send);
    workspace.poll_settings(&egui::Context::default());
    assert_eq!(workspace.appearance, Appearance::System);
    assert!(workspace.reset_settings_dialog.is_none());
    assert!(workspace.status.contains("Keychain is locked"));
    assert!(workspace.status.contains("Quick Look could not be updated"));
}

/// Check a recent source on the worker, including aliases into recovery.
pub(super) fn remember_recent_path(path: &std::path::Path) -> bool {
    use arcforge_core::archive::temporary::in_recovery_root;

    path.is_absolute()
        && !in_recovery_root(path)
        && path
            .canonicalize()
            .is_ok_and(|resolved| !in_recovery_root(&resolved))
}

/// The settings file in the user's configuration folder, or in the explicit
/// portable home. A malformed portable request disables persistence rather
/// than unexpectedly writing into the per-user profile.
pub fn settings_path() -> Result<Option<PathBuf>, String> {
    settings::location(
        dirs::config_dir(),
        std::env::var_os(settings::PORTABLE_HOME).as_deref(),
    )
}

#[cfg(target_os = "macos")]
fn uses_installed_settings(path: &Path) -> bool {
    std::env::var_os(settings::PORTABLE_HOME).is_none()
        && settings_path().ok().flatten().as_deref() == Some(path)
}

pub(super) enum SettingsRecovery {
    Unreadable,
    Reading(mpsc::Receiver<Option<Settings>>),
    Failed,
}

pub(super) const ZIP_WRITE_LIMITS: &str = "ZIP Write Limits…";
pub(super) const NEWER_SETTINGS_NOTICE: &str =
    "A newer ArcForge wrote these settings. Changes last until you quit.";

/// The ZIP Write Limits… command as the platform's menus name it: in
/// sentence case on Windows, where the alert it opens is too.
pub(super) fn zip_write_limits_command() -> String {
    platform_case(ZIP_WRITE_LIMITS)
}

#[derive(Default)]
pub(super) struct WriteLimitsDialog {
    alert: Option<(NativeAlertFuture, Waker, [ZipWriteProfile; 2])>,
}

pub(super) const MAC_METADATA: &str = "macOS Metadata in Archives…";

/// The macOS Metadata in Archives… command as the platform's menus name
/// it, in sentence case on Windows as ZIP Write Limits… is. It was macOS
/// Metadata in TAR… while the choice covered only TAR (#494, #553).
pub(super) fn mac_metadata_command() -> String {
    platform_case(MAC_METADATA)
}

/// The alert's title: the command without its ellipsis.
fn mac_metadata_title() -> String {
    platform_case("macOS Metadata in Archives")
}

#[derive(Default)]
pub(super) struct MacMetadataDialog {
    alert: Option<(NativeAlertFuture, Waker, Vec<AppleDoublePolicy>)>,
}

/// A choice of the setting as its alert, Settings and a preset name it.
pub(super) fn mac_metadata_policy_name(policy: AppleDoublePolicy) -> String {
    match policy {
        AppleDoublePolicy::Ask => "Ask".into(),
        AppleDoublePolicy::Always(choice) => mac_metadata_name(choice),
    }
}

/// A choice for macOS metadata in archives as the alert's button names it.
pub(super) fn mac_metadata_name(choice: AppleDoubleChoice) -> String {
    platform_case(match choice {
        AppleDoubleChoice::Apply => "Apply to Files",
        AppleDoubleChoice::Keep => "Keep as ._ Files",
        AppleDoubleChoice::Skip => "Leave Out",
    })
}

/// The macOS Metadata in Archives alert for the `current` choice: one
/// action for each choice this system offers, the current one first so that it is
/// the default button, and the choices in the order of the actions. macOS
/// has four; Windows and Linux, which cannot apply the metadata, three.
pub(super) fn mac_metadata_alert(
    current: AppleDoublePolicy,
    appearance: Appearance,
) -> (NativeAlert, Vec<AppleDoublePolicy>) {
    fn describe(policy: AppleDoublePolicy) -> String {
        let effect = match policy {
            AppleDoublePolicy::Ask => {
                "you choose for each extraction that has such files, before anything is written."
            }
            AppleDoublePolicy::Always(AppleDoubleChoice::Apply) => {
                "set as the extended attributes, Finder info and resource fork of the extracted file or folder; no ._ file is written."
            }
            AppleDoublePolicy::Always(AppleDoubleChoice::Keep) => {
                "each written as an ordinary file with its exact bytes, like any other file."
            }
            AppleDoublePolicy::Always(AppleDoubleChoice::Skip) => "neither applied nor written.",
        };
        format!("{} · {effect}", mac_metadata_policy_name(policy))
    }
    let choices: Vec<AppleDoublePolicy> = std::iter::once(current)
        .chain(
            AppleDoublePolicy::AVAILABLE
                .iter()
                .copied()
                .filter(|choice| *choice != current),
        )
        .collect();
    let mut detail = String::from(
        "An archive made on a Mac can hold the metadata of its files and folders in ._ files (AppleDouble), beside each item or in a __MACOSX folder.",
    );
    for (index, choice) in choices.iter().enumerate() {
        detail.push_str("\n\n");
        if index == 0 {
            detail.push_str("Active · ");
        }
        detail.push_str(&describe(*choice));
    }
    detail.push_str("\n\nApplies to Extract. A ._ file that holds more than metadata is always an ordinary file.");
    let actions = choices
        .iter()
        .map(|policy| match policy {
            AppleDoublePolicy::Ask => AlertAction {
                label: mac_metadata_policy_name(*policy).into(),
                access_key: 'S',
            },
            AppleDoublePolicy::Always(choice) => mac_metadata_action(*choice),
        })
        .collect();
    (
        NativeAlert {
            question: mac_metadata_title(),
            detail,
            details: None,
            actions,
            close_requested: None,
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Question,
            dismiss: Dismiss::Cancel,
            appearance,
        },
        choices,
    )
}

/// The button of `choice`, in the setting's alert and in the question of an
/// extraction.
pub(super) fn mac_metadata_action(choice: AppleDoubleChoice) -> AlertAction {
    AlertAction {
        label: mac_metadata_name(choice).into(),
        access_key: match choice {
            AppleDoubleChoice::Apply => 'A',
            AppleDoubleChoice::Keep => 'K',
            AppleDoubleChoice::Skip => 'L',
        },
    }
}

/// The line of an extraction review of an archive with AppleDouble members:
/// which choice applies, and the command that changes it.
pub(super) fn mac_metadata_line(policy: AppleDoublePolicy) -> String {
    format!(
        "macOS metadata in ._ files: {}. Change it with {}",
        mac_metadata_policy_name(policy),
        mac_metadata_command()
    )
}

#[derive(Default)]
pub(super) struct ResetSettingsDialog {
    alert: Option<(NativeAlertFuture, Waker)>,
    #[cfg(target_os = "macos")]
    shown_edition: Option<Edition>,
    #[cfg(target_os = "macos")]
    saving: Option<egui::Context>,
}

fn reset_settings_alert(appearance: Appearance, edition: Edition) -> NativeAlert {
    #[cfg(target_os = "macos")]
    let detail = {
        let filters = if edition.has(EditionFeature::Automation) {
            " Saved filters, preset defaults and program approvals will be removed."
        } else {
            ""
        };
        format!(
            "This restores the default preferences, panes and favorite folders.{filters} Your archives, activity log, presets and remembered passwords will stay."
        )
    };
    #[cfg(not(target_os = "macos"))]
    let saved = if edition.has(EditionFeature::Automation) {
        " the saved filters, the presets and their remembered passwords,"
    } else {
        ""
    };
    NativeAlert {
        question: "Reset ArcForge settings?".into(),
        #[cfg(target_os = "macos")]
        detail,
        #[cfg(not(target_os = "macos"))]
        detail: format!(
            "This removes everything you chose in Settings,{saved} the panes, the view and the folders in Files. The activity log, your archives and settings of newer versions stay."
        ),
        details: None,
        actions: vec![AlertAction {
            label: "Reset Settings".into(),
            access_key: 'R',
        }],
        close_requested: None,
        loses_data: true,
        destructive: Some(0),
        document_close: false,
        kind: AlertKind::Warning,
        dismiss: Dismiss::Cancel,
        appearance,
    }
}

fn profile_name(profile: ZipWriteProfile) -> &'static str {
    match profile {
        ZipWriteProfile::NoLimits => "No Limits",
        ZipWriteProfile::Standard => "Standard",
        ZipWriteProfile::LargeArchives => "Large Archives",
    }
}

pub(super) fn write_profile_summary(profile: ZipWriteProfile) -> String {
    if profile == ZipWriteProfile::NoLimits {
        return profile_name(profile).to_owned();
    }
    let limit = profile.limits().max_entry_bytes / (1024 * 1024 * 1024);
    format!("{} · {limit} GiB per entry", profile_name(profile))
}

/// The ZIP Write Limits alert for the `current` profile, and the two other
/// profiles its actions choose, in the order of the actions.
pub(super) fn write_limits_alert(
    current: ZipWriteProfile,
    appearance: Appearance,
) -> (NativeAlert, [ZipWriteProfile; 2]) {
    fn describe(profile: ZipWriteProfile) -> String {
        if profile == ZipWriteProfile::NoLimits {
            return format!(
                "{} · no entry, size, read or time limit. The disk keeps its free-space reserve, and Stop ends the write.",
                profile_name(profile)
            );
        }
        let limits = profile.limits();
        let gib = 1024 * 1024 * 1024;
        let entries = if limits.max_entries == u64::MAX {
            "any number of entries".to_owned()
        } else {
            format!(
                "up to {} entries",
                super::open_failure::group_digits(limits.max_entries)
            )
        };
        format!(
            "{} · {} GiB per entry, {} GiB total, {} GiB read, {} minutes, {entries}.",
            profile_name(profile),
            limits.max_entry_bytes / gib,
            limits.max_total_bytes / gib,
            limits.max_read_bytes / gib,
            limits.operation_timeout.as_secs() / 60,
        )
    }
    fn action(profile: ZipWriteProfile) -> AlertAction {
        let (label, access_key) = match profile {
            ZipWriteProfile::NoLimits => ("Remove Limits", 'R'),
            ZipWriteProfile::Standard => ("Use Standard", 'S'),
            ZipWriteProfile::LargeArchives => ("Use Large Archives", 'L'),
        };
        AlertAction {
            label: platform_case(label).into(),
            access_key,
        }
    }
    let mut others = ZipWriteProfile::ALL
        .into_iter()
        .filter(|profile| *profile != current);
    let alternatives = [
        others.next().expect("three profiles"),
        others.next().expect("three profiles"),
    ];
    (
        NativeAlert {
            // Windows writes the title and buttons in sentence case, from
            // New Archive and from the Archive menu alike (#502).
            question: platform_case("ZIP Write Limits"),
            detail: format!(
                "Active · {}\n\n{}\n\n{}\n\nApplies to New Archive, Add and Replace, and Save.",
                describe(current),
                describe(alternatives[0]),
                describe(alternatives[1]),
            ),
            details: None,
            actions: alternatives.map(action).into(),
            close_requested: None,
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Question,
            dismiss: Dismiss::Cancel,
            appearance,
        },
        alternatives,
    )
}

pub(super) fn write_limit_error(error: &ArchiveError) -> String {
    let message = super::native_path::archive_error(error);
    match error {
        ArchiveError::LimitExceeded(reason) if reason.ends_with("would require ZIP64") => {
            format!("{message}. Allow ZIP64 under Advanced on the page Compression.")
        }
        ArchiveError::LimitExceeded(_) => {
            format!(
                "{message}. Review {} or reduce the size of the operation.",
                zip_write_limits_command()
            )
        }
        _ => message,
    }
}

impl ArchiveWorkspace {
    #[cfg(feature = "native-capture")]
    pub(super) fn capture_write_limits_alert(&self) -> Option<NativeAlert> {
        self.write_limits_dialog.as_ref()?.alert.as_ref()?;
        Some(write_limits_alert(self.zip_write_profile, self.appearance).0)
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture_reset_settings_alert(&self) -> Option<NativeAlert> {
        self.reset_settings_dialog.as_ref()?.alert.as_ref()?;
        #[cfg(target_os = "macos")]
        let edition = self.reset_settings_dialog.as_ref()?.shown_edition?;
        #[cfg(not(target_os = "macos"))]
        let edition = self.edition();
        Some(reset_settings_alert(self.appearance, edition))
    }

    pub(super) fn set_zip_write_profile(
        &mut self,
        profile: ZipWriteProfile,
        context: &egui::Context,
    ) {
        self.zip_write_profile = profile;
        self.save_setting(Change::ZipWriteProfile(profile), context);
    }

    pub(super) fn service_write_limits<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(dialog) = &mut self.write_limits_dialog else {
            return;
        };
        if dialog.alert.is_none() {
            let (alert, alternatives) = write_limits_alert(self.zip_write_profile, self.appearance);
            dialog.alert = present_alert(&mut self.native_alerts, alert, parent).map(|future| {
                (
                    future,
                    Waker::from(Arc::new(PickerRepaint(context.clone()))),
                    alternatives,
                )
            });
            if dialog.alert.is_none() {
                self.write_limits_dialog = None;
                self.error = Some("Could not show ZIP Write Limits.".into());
                return;
            }
        }
        let (future, waker, alternatives) = dialog.alert.as_mut().expect("alert was presented");
        if let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
            let alternatives = *alternatives;
            self.write_limits_dialog = None;
            match answer {
                NativeAlertAnswer::Action(index) if index < alternatives.len() => {
                    let chosen = alternatives[index];
                    self.status = format!("ZIP write limits · {}", write_profile_summary(chosen));
                    self.set_zip_write_profile(chosen, context);
                }
                NativeAlertAnswer::Unavailable(reason) => {
                    self.error = Some(escape_display(&format!(
                        "Could not show ZIP Write Limits: {reason}"
                    )));
                }
                _ => {}
            }
            context.request_repaint();
        }
    }

    pub(super) fn set_apple_double_policy(
        &mut self,
        policy: AppleDoublePolicy,
        context: &egui::Context,
    ) {
        self.apple_double_policy = policy;
        self.save_setting(Change::AppleDouble(policy), context);
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture_mac_metadata_alert(&self) -> Option<NativeAlert> {
        self.mac_metadata_dialog.as_ref()?.alert.as_ref()?;
        Some(mac_metadata_alert(self.apple_double_policy, self.appearance).0)
    }

    pub(super) fn service_mac_metadata<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(dialog) = &mut self.mac_metadata_dialog else {
            return;
        };
        if dialog.alert.is_none() {
            let (alert, choices) = mac_metadata_alert(self.apple_double_policy, self.appearance);
            dialog.alert = present_alert(&mut self.native_alerts, alert, parent).map(|future| {
                (
                    future,
                    Waker::from(Arc::new(PickerRepaint(context.clone()))),
                    choices,
                )
            });
            if dialog.alert.is_none() {
                self.mac_metadata_dialog = None;
                self.error = Some(format!("Could not show {}.", mac_metadata_title()));
                return;
            }
        }
        let (future, waker, choices) = dialog.alert.as_mut().expect("alert was presented");
        if let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
            let choices = std::mem::take(choices);
            self.mac_metadata_dialog = None;
            match answer {
                NativeAlertAnswer::Action(index) if index < choices.len() => {
                    let chosen = choices[index];
                    self.status = format!(
                        "macOS metadata in archives · {}",
                        mac_metadata_policy_name(chosen)
                    );
                    self.set_apple_double_policy(chosen, context);
                }
                NativeAlertAnswer::Unavailable(reason) => {
                    self.error = Some(escape_display(&format!(
                        "Could not show {}: {reason}",
                        mac_metadata_title()
                    )));
                }
                _ => {}
            }
            context.request_repaint();
        }
    }

    pub(super) fn service_reset_settings<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let edition = self.edition();
        let Some(dialog) = &mut self.reset_settings_dialog else {
            return;
        };
        #[cfg(target_os = "macos")]
        if dialog.saving.is_some() {
            return;
        }
        if dialog.alert.is_none() {
            #[cfg(target_os = "macos")]
            {
                dialog.shown_edition = Some(edition);
            }
            dialog.alert = present_alert(
                &mut self.native_alerts,
                reset_settings_alert(self.appearance, edition),
                parent,
            )
            .map(|future| {
                (
                    future,
                    Waker::from(Arc::new(PickerRepaint(context.clone()))),
                )
            });
            if dialog.alert.is_none() {
                self.reset_settings_dialog = None;
                self.error = Some("Could not show the reset settings confirmation.".into());
                return;
            }
        }
        let (future, waker) = dialog.alert.as_mut().expect("alert was presented");
        if let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
            #[cfg(target_os = "macos")]
            let edition_changed = dialog.shown_edition != Some(edition);
            self.reset_settings_dialog = None;
            match answer {
                #[cfg(target_os = "macos")]
                NativeAlertAnswer::Action(0) if edition_changed => {
                    self.error = Some(
                        "Your edition changed. Review the reset options again in Settings.".into(),
                    );
                }
                #[cfg(target_os = "macos")]
                NativeAlertAnswer::Action(0) => self.begin_settings_reset(context),
                #[cfg(not(target_os = "macos"))]
                NativeAlertAnswer::Action(0) => self.reset_owned_settings(context),
                NativeAlertAnswer::Unavailable(reason) => {
                    self.error = Some(escape_display(&format!(
                        "Could not reset settings: {reason}"
                    )));
                }
                _ => {}
            }
            context.request_repaint();
        }
    }

    #[cfg(target_os = "macos")]
    fn begin_settings_reset(&mut self, context: &egui::Context) {
        if self.settings_read_only() {
            self.error = Some(
                "Could not reset settings. ArcForge cannot safely replace this settings file."
                    .into(),
            );
            return;
        }
        let change = Change::ResetOwned {
            edition: self.edition(),
            viewer_revision: self.use_system_viewer.snapshot().0,
            retention_revision: self.activity.choice.snapshot().0,
        };
        let Some(path) = self.settings_path.clone() else {
            change.apply(&mut self.stored);
            self.use_system_viewer
                .choose(self.stored.use_system_viewer_for_previews());
            self.activity.choice.choose(ActivityRetention::default());
            self.reset_owned_settings(context);
            return;
        };
        // Keep the command pending until the worker has replaced the file.
        // No rollback can reconstruct the selection, watchers or activity log.
        if self.queue_setting(path, change, context) {
            self.reset_settings_dialog = Some(ResetSettingsDialog {
                saving: Some(context.clone()),
                ..Default::default()
            });
        } else {
            self.error = Some(format!("Could not reset settings. {}", self.status));
        }
    }

    fn reset_owned_settings(&mut self, context: &egui::Context) {
        self.desktop_toolbar_layout = DesktopToolbar::default();
        self.show_desktop_toolbar = true;
        self.appearance = Appearance::System;
        super::appearance::apply(context, self.appearance);
        self.zip_write_profile = ZipWriteProfile::default();
        self.apple_double_policy = AppleDoublePolicy::default();
        self.preferred_editors.clear();
        self.set_display_choices(SizeUnits::default(), false);
        self.leave_out_download_mark = false;
        self.set_not_archives(Arc::new(Settings::default().not_archives()));
        self.set_every_volume_listed(false);
        if self.has(EditionFeature::Automation) {
            #[cfg(target_os = "macos")]
            {
                self.saved_filters = self.stored.saved();
            }
            #[cfg(not(target_os = "macos"))]
            {
                self.saved_filters = Settings::default().saved();
            }
        }
        self.operations.set_concurrency(JobConcurrency::Automatic);
        #[cfg(not(target_os = "macos"))]
        self.activity.set_retention(ActivityRetention::default());
        #[cfg(target_os = "macos")]
        {
            self.activity.refresh_rows();
            let current = self.activity.choice.snapshot().1;
            if self.activity.retention() != current {
                self.activity.set_retention(current);
            }
        }
        self.set_hidden_files_shown(false);
        #[cfg(target_os = "macos")]
        self.refresh_archive_visibility(context);
        self.show_sidebar = true;
        self.show_inspector = true;
        self.saved_panes = (true, true);
        self.preferred_view = ViewMode::Outline;
        self.large_list_icons = false;
        self.column_mask = super::Column::initial_mask();
        self.auto_size_columns = true;
        self.column_widths = [0; ARCHIVE_COLUMN_SLOTS];
        self.column_order = super::columns::ColumnOrder::default();
        self.column_resize = None;
        self.column_move = None;
        let reorder = self.list_order.folders_first && self.document.is_some();
        self.list_order.folders_first = false;
        self.saved_folders_first = false;
        if self.document.is_none() {
            self.view_mode = ViewMode::Outline;
            self.applied_view_mode = ViewMode::Outline;
        }
        self.sidebar_width = 0.0;
        self.inspector_width = 0.0;
        #[cfg(target_os = "macos")]
        {
            self.loaded_pane_sizes = None;
        }
        let custom: Vec<PathBuf> = self
            .favorite_places
            .iter()
            .map(|place| place.path.clone())
            .collect();
        self.favorite_places.clear();
        self.favorite_label_edit = None;
        self.expanded_places
            .retain(|path| !custom.iter().any(|root| path.starts_with(root)));
        for root in &custom {
            self.deselect_files_under(root);
        }
        if let Some(browser) = &mut self.filesystem {
            if let Err(error) = browser.set_custom_places(&[]) {
                self.filesystem_error = Some(error);
            }
            if let Err(error) = browser.watch(&self.expanded_places) {
                self.filesystem_error = Some(error);
            }
            self.rebuild_favorites_rows();
        }
        #[cfg(not(target_os = "macos"))]
        if self.settings_recovery.take().is_some() {
            self.load_activity(ActivityRetention::default(), context);
        }
        #[cfg(not(target_os = "macos"))]
        self.save_setting(
            Change::ResetOwned {
                edition: self.edition(),
            },
            context,
        );
        #[cfg(target_os = "macos")]
        context.request_repaint_of(egui::ViewportId::ROOT);
        self.presets = self.stored.presets();
        if reorder {
            self.filter(context);
        }
        self.return_to_general_after_reset();
        self.status = "ArcForge settings were reset.".into();
    }

    #[cfg(target_os = "macos")]
    pub fn use_system_viewer_for_previews(&self) -> bool {
        self.use_system_viewer.snapshot().1
    }

    /// Use the same live preview preference as another document window.
    /// Call after loading the new window's settings and before it opens a preview.
    #[cfg(target_os = "macos")]
    pub fn share_preview_viewer_with(&mut self, other: &Self) {
        self.use_system_viewer = Arc::clone(&other.use_system_viewer);
    }

    pub fn hidden_files_shown(&self) -> bool {
        self.show_hidden_files
    }

    /// Show or leave out hidden entries in Favorites without saving the
    /// choice. Cached folders are scanned again.
    pub(super) fn set_hidden_files_shown(&mut self, show: bool) {
        self.show_hidden_files = show;
        #[cfg(target_os = "macos")]
        if self.document.is_none() && self.current.is_none() {
            self.list_order.show_hidden = show;
            self.applied_list_order.show_hidden = show;
        }
        if let Some(browser) = &mut self.filesystem {
            browser.set_show_hidden(show);
            self.rebuild_favorites_rows();
        }
    }

    pub(super) fn change_hidden_files_shown(&mut self, show: bool, context: &egui::Context) {
        if show != self.show_hidden_files {
            self.set_hidden_files_shown(show);
            self.save_setting(Change::ShowHiddenFiles(show), context);
            #[cfg(target_os = "macos")]
            self.refresh_archive_visibility(context);
        }
    }

    /// An explicit Reveal needs the actual row in this window. It does
    /// not change the default for new windows.
    #[cfg(target_os = "macos")]
    pub(super) fn reveal_hidden_rows(&mut self) {
        if !self.show_hidden_files {
            self.set_hidden_files_shown(true);
        }
        self.list_order.show_hidden = true;
    }

    /// Settings can change while a window is saving or opening. Rebuild
    /// its rows once the current job is done, without canceling the job.
    #[cfg(target_os = "macos")]
    pub(super) fn refresh_archive_visibility(&mut self, context: &egui::Context) {
        if self.list_order.show_hidden == self.show_hidden_files
            && self.applied_list_order.show_hidden == self.show_hidden_files
        {
            return;
        }
        if self.document.is_none() && self.current.is_none() {
            self.list_order.show_hidden = self.show_hidden_files;
            self.applied_list_order.show_hidden = self.show_hidden_files;
        } else if self.can_change_folder_order()
            && self.inline_rename.is_none()
            && self.current.is_none()
        {
            self.list_order.show_hidden = self.show_hidden_files;
            self.filter(context);
        }
    }

    pub(super) fn change_toolbar_shown(&mut self, show: bool, context: &egui::Context) {
        if show != self.show_desktop_toolbar {
            self.show_desktop_toolbar = show;
            self.save_setting(Change::DesktopToolbarVisible(show), context);
            context.request_repaint();
        }
    }

    /// Use these units and dates without saving them.
    fn set_display_choices(&mut self, units: SizeUnits, relative_dates: bool) {
        self.size_units = units;
        self.relative_dates = relative_dates;
        super::display::choose(units, relative_dates);
    }

    pub(super) fn change_display(
        &mut self,
        units: SizeUnits,
        relative_dates: bool,
        context: &egui::Context,
    ) {
        if units != self.size_units {
            self.save_setting(Change::SizeUnits(units), context);
        }
        if relative_dates != self.relative_dates {
            self.save_setting(Change::RelativeDates(relative_dates), context);
        }
        self.set_display_choices(units, relative_dates);
        context.request_repaint();
    }

    /// Treat files with these extensions as documents without saving the
    /// choice.
    pub(super) fn set_not_archives(&mut self, extensions: Arc<Vec<String>>) {
        self.not_archives = extensions.clone();
        if let Some(browser) = &mut self.filesystem {
            browser.set_not_archives(extensions);
            self.rebuild_favorites_rows();
        }
    }

    /// Whether Settings lists files named as `path` as documents.
    pub(super) fn is_document(&self, path: &Path) -> bool {
        arcforge_core::settings::is_not_archive(&self.not_archives, path)
    }

    /// List or leave out follow-up volumes without saving the choice.
    pub(super) fn set_every_volume_listed(&mut self, every: bool) {
        self.list_every_volume = every;
        if let Some(browser) = &mut self.filesystem {
            browser.set_list_every_volume(every);
            self.rebuild_favorites_rows();
        }
    }

    /// Read the saved settings at `path` once at startup, before the first
    /// frame, and save later choices there. A file that cannot be read
    /// leaves the defaults and is not overwritten.
    pub fn load_settings(&mut self, path: PathBuf, context: &egui::Context) {
        let loaded = Settings::load(&path);
        self.settings_path = Some(path);
        match loaded {
            Ok(settings) => self.apply_loaded_settings(settings, context),
            Err(error) => {
                self.settings_recovery = Some(SettingsRecovery::Unreadable);
                self.status = format!(
                    "Settings could not be read ({error}). ArcForge uses its defaults and leaves the file as it is."
                );
                self.load_activity(ActivityRetention::Session, context);
            }
        }
        #[cfg(target_os = "macos")]
        if self
            .settings_path
            .as_deref()
            .is_some_and(uses_installed_settings)
            && !self.settings_from_newer_version
            && self.settings_recovery.is_none()
        {
            self.save_setting(Change::Refresh, context);
        }
    }

    fn apply_loaded_settings(&mut self, settings: Settings, context: &egui::Context) {
        let reorder =
            self.document.is_some() && self.list_order.folders_first != settings.folders_first();
        let recovered = self.settings_recovery.take().is_some();
        self.stored = settings.clone();
        #[cfg(target_os = "macos")]
        self.use_system_viewer
            .choose(settings.use_system_viewer_for_previews());
        self.presets = settings.presets();
        self.desktop_toolbar_layout = settings.desktop_toolbar();
        self.show_desktop_toolbar = settings.desktop_toolbar_visible();
        self.appearance = settings.appearance();
        self.zip_write_profile = settings.zip_write_profile();
        self.apple_double_policy = settings.apple_double();
        self.preferred_editors = settings.preferred_editors();
        self.set_display_choices(settings.size_units(), settings.relative_dates());
        self.leave_out_download_mark = settings.leave_out_download_mark();
        self.set_not_archives(Arc::new(settings.not_archives()));
        self.set_every_volume_listed(settings.list_every_volume());
        self.operations.set_concurrency(settings.job_concurrency());
        self.set_hidden_files_shown(settings.show_hidden_files());
        self.show_sidebar = settings.favorites_visible();
        self.show_inspector = settings.inspector_visible();
        self.favorite_places = settings.favorite_places();
        self.recent_archives = settings.recent_archives();
        self.saved_filters = settings.saved();
        #[cfg(target_os = "macos")]
        {
            self.loaded_pane_sizes = settings.pane_sizes();
        }
        if let Some(sizes) = settings.pane_sizes() {
            self.sidebar_width = sizes.favorites;
            self.inspector_width = sizes.inspector;
        }
        self.saved_panes = (self.show_sidebar, self.show_inspector);
        self.preferred_view = settings.list_view();
        self.large_list_icons = settings.large_list_icons();
        self.column_mask = settings
            .archive_columns()
            .unwrap_or_else(super::Column::initial_mask)
            | super::Column::Name.bit();
        self.auto_size_columns = settings.auto_size_columns();
        self.column_widths = settings.archive_column_widths();
        let saved = settings.archive_column_order();
        self.column_order = if saved.is_empty() {
            super::columns::ColumnOrder::default()
        } else {
            super::columns::ColumnOrder::from_saved(&saved)
        };
        self.list_order.folders_first = settings.folders_first();
        self.saved_folders_first = settings.folders_first();
        if self.document.is_none() {
            self.view_mode = self.preferred_view;
            self.applied_view_mode = self.preferred_view;
        }
        if recovered {
            self.refresh_favorite_places();
            if reorder {
                self.filter(context);
            }
        }
        self.load_activity(settings.activity_retention(), context);
        if settings.uses_newer_schema() {
            self.note_newer_settings();
        }
        if self.style_retina.is_some() {
            super::appearance::apply(context, self.appearance);
        }
    }

    pub(super) fn can_reset_preferences(&self) -> bool {
        !self.windows_workspace
            || (self.settings_recovery.is_none() && !self.settings_from_newer_version)
    }

    /// The file may have changed externally. Never send a pending write to
    /// discover whether it has become readable again.
    pub(super) fn retry_settings(&mut self, context: &egui::Context) {
        let Some(path) = self.settings_path.clone() else {
            return;
        };
        if !matches!(
            self.settings_recovery,
            Some(SettingsRecovery::Unreadable | SettingsRecovery::Failed)
        ) {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let wake = context.clone();
        let started = std::thread::Builder::new()
            .name("arcforge-read-settings".into())
            .spawn(move || {
                let _ = sender.send(Settings::load(&path).ok());
                wake.request_repaint();
            });
        self.settings_recovery = Some(if started.is_ok() {
            SettingsRecovery::Reading(receiver)
        } else {
            SettingsRecovery::Failed
        });
    }

    fn poll_settings_retry(&mut self, context: &egui::Context) {
        let Some(SettingsRecovery::Reading(receiver)) = &self.settings_recovery else {
            return;
        };
        match receiver.try_recv() {
            Err(mpsc::TryRecvError::Empty) => (),
            Ok(Some(settings)) => {
                self.status = "Settings reloaded.".into();
                self.apply_loaded_settings(settings, context);
            }
            Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                self.settings_recovery = Some(SettingsRecovery::Failed);
            }
        }
    }

    /// Refresh the presets, filters and Recents shared with other windows
    /// and processes when this window gains focus.
    pub(super) fn refresh_shared_settings(&mut self, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        if self.saving_reset() {
            return;
        }
        if self.settings_recovery.is_none() {
            self.save_setting(Change::Refresh, context);
        }
    }

    pub(super) fn settings_read_only(&self) -> bool {
        self.settings_from_newer_version
            || (cfg!(target_os = "macos") && self.settings_recovery.is_some())
    }

    /// Queue `change` for the settings file, when there is one.
    pub(super) fn save_setting(&mut self, change: Change, context: &egui::Context) {
        change.apply(&mut self.stored);
        #[cfg(target_os = "macos")]
        if change.changes_preview_viewer() {
            self.use_system_viewer
                .choose(self.stored.use_system_viewer_for_previews());
            context.request_repaint_of(egui::ViewportId::ROOT);
        }
        if self.settings_from_newer_version
            || (self.windows_workspace && self.settings_recovery.is_some())
        {
            return;
        }
        #[cfg(target_os = "macos")]
        if self.settings_recovery.is_some() {
            self.status = format!(
                "The {} could not be saved because the settings file could not be read at startup.",
                change.name()
            );
            return;
        }
        let Some(path) = self.settings_path.clone() else {
            return;
        };
        self.queue_setting(path, change, context);
    }

    #[cfg(target_os = "macos")]
    pub(super) fn queue_preset_import(
        &mut self,
        items: Arc<[Saved<Preset>]>,
        context: &egui::Context,
    ) -> bool {
        let Some(path) = self.settings_path.clone() else {
            return false;
        };
        !self.settings_read_only()
            && self.queue_setting(path, Change::Preset(PresetChange::Import(items)), context)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn queue_preset_edit(
        &mut self,
        edit: Box<PresetEdit>,
        password: Option<arcforge_core::archive::ArchivePassword>,
        context: &egui::Context,
    ) -> bool {
        let Some(path) = self.settings_path.clone() else {
            self.error = Some("The preset could not be saved without a settings file.".into());
            return false;
        };
        if self.settings_read_only() || !edit.apply(&mut self.stored.clone()) {
            self.error = Some("The preset could not be saved. Check the current settings.".into());
            return false;
        }
        if !self.queue_write(
            path,
            Change::Preset(PresetChange::Edit(edit)),
            context,
            password,
        ) {
            self.error = Some(self.status.clone());
            return false;
        }
        // Only poll_settings may activate a saved default, a newly approved
        // program or a reference to a password accepted by Keychain.
        true
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn await_preset_write(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self
            .settings_saver
            .as_ref()
            .is_some_and(|saver| saver.waiting != 0)
        {
            assert!(
                Instant::now() < deadline,
                "the settings worker did not answer"
            );
            self.poll_settings(&egui::Context::default());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Simulate a queued refresh whose reply arrives in the next frame.
    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn poll_before_preset_refresh(&mut self, context: &egui::Context) {
        let deadline = Instant::now() + Duration::from_secs(10);
        let saver = self.settings_saver.as_mut().unwrap();
        assert_eq!(saver.waiting, 1);
        saver.waiting += 1;
        while self.settings_saver.as_ref().unwrap().waiting > 1 {
            assert!(Instant::now() < deadline);
            self.poll_settings(context);
            std::thread::sleep(Duration::from_millis(1));
        }
        self.settings_saver.as_mut().unwrap().waiting -= 1;
        assert!(self.queue_setting(
            self.settings_path.clone().unwrap(),
            Change::Refresh,
            context
        ));
    }

    fn queue_setting(&mut self, path: PathBuf, change: Change, context: &egui::Context) -> bool {
        self.queue_write(
            path,
            change,
            context,
            #[cfg(target_os = "macos")]
            None,
        )
    }

    fn queue_write(
        &mut self,
        path: PathBuf,
        change: Change,
        context: &egui::Context,
        #[cfg(target_os = "macos")] password: Option<arcforge_core::archive::ArchivePassword>,
    ) -> bool {
        if self.settings_saver.is_none() {
            match SettingsSaver::start(
                path,
                context.clone(),
                self.credentials.clone(),
                #[cfg(target_os = "macos")]
                Arc::clone(&self.use_system_viewer),
                #[cfg(target_os = "macos")]
                Arc::clone(&self.activity.choice),
            ) {
                Ok(saver) => self.settings_saver = Some(saver),
                Err(error) => {
                    self.status = format!("The {} could not be saved: {error}", change.name());
                    return false;
                }
            }
        }
        let name = change.name();
        if let Some(saver) = &mut self.settings_saver {
            #[cfg(target_os = "macos")]
            let change = SettingsWrite(change, password);
            if saver.changes.send(change).is_ok() {
                saver.waiting += 1;
                return true;
            }
            self.settings_saver = None;
            self.status = format!(
                "The {} could not be saved: the settings worker stopped.",
                name
            );
        }
        false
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

    pub(super) fn save_folder_order(&mut self, context: &egui::Context) {
        let applied = self.applied_list_order.folders_first;
        if self.document.is_some()
            && self.list_order.folders_first == applied
            && self.saved_folders_first != applied
        {
            self.saved_folders_first = applied;
            self.save_setting(Change::FoldersFirst(applied), context);
        }
    }

    /// Save the main window's size, for platforms where ArcForge restores
    /// it itself. macOS keeps the frame with AppKit.
    ///
    /// Not when the file could not be read: the save would be refused, and
    /// its error would replace the one that says why.
    pub fn save_window_size(&mut self, size: WindowSize, context: &egui::Context) {
        if self.settings_recovery.is_none() {
            self.save_setting(Change::Window(size), context);
        }
    }

    #[cfg(target_os = "macos")]
    fn saving_reset(&self) -> bool {
        self.reset_settings_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.saving.is_some())
    }

    /// Save layout changes not saved yet, before quitting.
    pub fn save_layout(&mut self, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        if self.saving_reset() {
            return;
        }
        self.save_opened_recent_archive(context);
        self.save_pane_changes(context);
        self.save_folder_order(context);
        if self.sidebar_width > 0.0 && self.inspector_width > 0.0 {
            let sizes = PaneSizes {
                favorites: self.sidebar_width,
                inspector: self.inspector_width,
            };
            // Another window might have reset or resized these panes.
            #[cfg(target_os = "macos")]
            if self.loaded_pane_sizes == Some(sizes) {
                return;
            }
            self.save_setting(Change::PaneSizes(sizes), context);
        }
    }

    pub(super) fn poll_settings(&mut self, context: &egui::Context) {
        self.poll_settings_retry(context);
        self.poll_activity();
        let Some(saver) = &mut self.settings_saver else {
            return;
        };
        let mut newer_version = self.settings_from_newer_version;
        let mut forgotten = Vec::new();
        #[cfg(target_os = "macos")]
        let mut warnings = Vec::new();
        #[cfg(target_os = "macos")]
        let mut reset = None;
        #[cfg(target_os = "macos")]
        let mut imported = None;
        loop {
            let (changes, report) = match saver.results.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    #[cfg(target_os = "macos")]
                    if self.saving_reset() && reset.is_none() {
                        reset = Some(false);
                    }
                    self.settings_saver = None;
                    #[cfg(target_os = "macos")]
                    imported.get_or_insert(false);
                    break;
                }
            };
            saver.waiting = saver.waiting.saturating_sub(changes);
            #[cfg(target_os = "macos")]
            if let Some(inserted) = report.imported {
                imported = Some(inserted && report.result.is_ok());
            }
            let current = saver.waiting == 0;
            #[cfg(target_os = "macos")]
            if report.preset_conflict {
                warnings.push("The preset changed elsewhere. ArcForge kept the saved version. Reopen it to try again.".to_owned());
            }
            #[cfg(target_os = "macos")]
            let current = current || report.reset;
            #[cfg(target_os = "macos")]
            if report.reset {
                reset = Some(report.result.is_ok());
            }
            match report.result {
                Err(SaveFailure::NewerVersion) => newer_version = true,
                Ok(settings) => {
                    newer_version |= settings.uses_newer_schema();
                    // A later change is not in this file yet.
                    if current && !newer_version {
                        self.presets = settings.presets();
                        self.saved_filters = settings.saved();
                        self.recent_archives = settings.recent_archives();
                        self.stored = settings;
                    }
                }
                Err(SaveFailure::Other(error)) => self.status = error,
            }
            if let Some(warning) = report.credential_warning {
                #[cfg(target_os = "macos")]
                warnings.push(warning);
                #[cfg(not(target_os = "macos"))]
                {
                    self.status = warning;
                }
            }
            #[cfg(target_os = "macos")]
            if let Some(warning) = report.preview_warning {
                warnings.push(warning);
            }
            forgotten.extend(report.forgotten_passwords);
        }
        self.clear_forgotten_preset_passwords(&forgotten);
        #[cfg(target_os = "macos")]
        if let Some(success) = imported {
            self.preset_import_result(success);
        }
        if newer_version {
            self.note_newer_settings();
        }
        #[cfg(target_os = "macos")]
        if let Some(success) = reset
            && let Some(context) = self
                .reset_settings_dialog
                .take()
                .and_then(|dialog| dialog.saving)
        {
            if success {
                self.reset_owned_settings(&context);
            } else {
                self.error =
                    Some("Could not reset settings. Your current settings have been kept.".into());
            }
        }
        #[cfg(target_os = "macos")]
        if !warnings.is_empty() {
            self.status = warnings.join(" ");
        }
    }

    fn note_newer_settings(&mut self) {
        self.settings_from_newer_version = true;
    }

    pub(super) fn save_opened_recent_archive(&mut self, context: &egui::Context) {
        if let Some((path, bookmark)) = self.pending_recent_archive.take() {
            self.save_setting(
                Change::RecentArchive {
                    change: super::RecentArchiveChange::Opened(path),
                    bookmark,
                },
                context,
            );
        }
    }

    pub fn change_recent_archives(
        &mut self,
        change: super::RecentArchiveChange,
        context: &egui::Context,
    ) {
        self.save_opened_recent_archive(context);
        change.apply(&mut self.recent_archives);
        self.save_setting(
            Change::RecentArchive {
                change,
                bookmark: None,
            },
            context,
        );
    }

    fn clear_forgotten_preset_passwords(&mut self, forgotten: &[CredentialId]) {
        if forgotten.is_empty() {
            return;
        }
        let changed = self
            .presets
            .items()
            .iter()
            .filter(|item| preset_credential(item).is_some_and(|id| forgotten.contains(id)));
        let mut presets = self.presets.clone();
        for mut item in changed.cloned() {
            match &mut item.value {
                Ok(Preset::Create(preset)) => preset.password = Some(PasswordPolicy::Ask),
                Ok(Preset::Extract(preset)) => preset.password = Some(PasswordPolicy::Ask),
                Err(_) => continue,
            }
            let _ = presets.put(item, None);
        }
        self.stored.set_presets(&presets);
        self.presets = presets;
    }
}
