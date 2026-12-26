//! What this edition of the app offers: one set of features in the core
//! ([`BuildVariant::has`]), asked here for every command. What an edition
//! leaves out has no menu item and does nothing when it is reached another
//! way; docs/decisions/build-variants.md says what that is.

use arcforge_core::archive::{ArchiveError, UpdateMode};
use arcforge_core::{BuildVariant, EditionFeature};

use super::edits::EditAction;
use super::help::HelpItem;
use super::jobs::Task;
use super::row_menu::{MenuCommand, MenuEntry};
use super::{ArchiveWorkspace, WorkspaceCommand};

impl WorkspaceCommand {
    /// The feature this command is a part of, or `None` for a command that
    /// every edition has.
    fn feature(&self) -> Option<EditionFeature> {
        Some(match self {
            #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
            Self::OpenAsFolder | Self::OpenMountedFolder(_) | Self::UnmountArchive(_) => {
                return None;
            }
            #[cfg(target_os = "macos")]
            Self::EjectArchiveByForce(_) | Self::StopFolderRead(..) => return None,
            Self::NewArchiveWith(_)
            | Self::ExtractWith(_)
            | Self::OpenPresetSettings
            | Self::SelectByFilter(_)
            | Self::ToggleCollectMode
            | Self::NewArchiveFromCollection
            | Self::ClearCollection => EditionFeature::Automation,
            Self::ConvertArchive => EditionFeature::Conversion,
            Self::ArchivePassword => EditionFeature::ProtectedArchives,
            Self::RenameSelected => EditionFeature::Renaming,
            Self::AddFiles(mode) | Self::AddFolder(mode) if *mode != UpdateMode::AddReplace => {
                EditionFeature::UpdateFromDisk
            }
            Self::NewArchive
            | Self::RepairArchive
            | Self::RebuildVolumes
            | Self::ZipWriteLimits
            | Self::MacMetadata => EditionFeature::Creating,
            // Rename…, Move To… and the Trash change the archive's own file.
            Self::MoveArchive(_)
            | Self::AddFiles(_)
            | Self::AddFolder(_)
            | Self::PortableCleanup
            | Self::DeleteSelected
            | Self::NewFolder
            | Self::Save
            | Self::SaveAs
            | Self::ConvertFilenamesToUtf8
            | Self::ToggleStagedChanges
            | Self::ToggleDirectMode => EditionFeature::Editing,
            Self::ForgetRememberedPassword | Self::ForgetAllRememberedPasswords => {
                EditionFeature::Passwords
            }
            // Cut, Copy, Paste, Undo and Redo also edit text.
            Self::Cut
            | Self::Undo
            | Self::Redo
            | Self::OpenArchive
            | Self::OpenByPath
            | Self::OpenAs
            | Self::OpenAsInterpretation(_)
            | Self::OpenSettings
            | Self::OpenToolbarSettings
            | Self::OpenPlacesSettings
            | Self::ShowActivity
            | Self::FindCommand
            | Self::ReviewSettingsFilenameFallback { .. }
            | Self::ResetWorkspaceSettings
            | Self::CloseArchive
            | Self::CloseWindow
            | Self::NewWindow
            | Self::QuitApplication
            | Self::ReopenArchive
            | Self::FilenameEncoding
            | Self::ExportListing { .. }
            | Self::ExportMessages
            | Self::ExtractAll
            | Self::ExtractSelected
            | Self::TestArchive
            | Self::PreviewSelected
            | Self::OpenPreviewWindow
            | Self::BrowseImagesFullScreen
            | Self::SelectAllPreview
            | Self::CopyPreview
            | Self::ViewOutline
            | Self::ViewFlat
            | Self::ViewColumns
            | Self::ViewIcons
            | Self::ViewFlatList
            | Self::ToggleLargeListIcons
            | Self::ToggleFoldersFirst
            | Self::SortBy(_)
            | Self::SortDescending(_)
            | Self::ToggleColumn(_)
            | Self::MoveColumn { .. }
            | Self::ToggleAutoSizeColumns
            | Self::GoBack
            | Self::GoForward
            | Self::OpenSelectedFolder
            | Self::GoToEnclosingFolder
            | Self::ToggleFavorites
            | Self::ToggleInspector
            | Self::ToggleDesktopToolbar
            | Self::SelectInspectorTab(_)
            | Self::FocusSearch
            | Self::FocusFilesSearch
            | Self::FocusPreviousPane
            | Self::FocusNextPane
            | Self::ToggleSearch
            | Self::SearchQuery(_)
            | Self::FilesSearchQuery(_)
            | Self::RefreshSelectedPlace
            | Self::SelectAll
            | Self::ClearSelection
            | Self::CancelOperation
            | Self::Copy
            | Self::Paste
            | Self::Appearance(_)
            | Self::ToggleHiddenFiles
            | Self::Help(_) => return None,
        })
    }
}

impl WorkspaceCommand {
    pub(crate) fn offered_in(&self, edition: BuildVariant) -> bool {
        match self {
            // The small edition does not offer what it can never do.
            #[cfg(target_os = "macos")]
            Self::OpenAsFolder => edition != BuildVariant::UnpackerFree,
            // The small edition reads no Outlook files.
            Self::ExportMessages => edition != BuildVariant::UnpackerFree,
            // The pointer to ArcForge is only in an edition that creates
            // no archive.
            Self::Help(HelpItem::CreatingArchives) => !edition.has(EditionFeature::Creating),
            command => command.feature().is_none_or(|feature| edition.has(feature)),
        }
    }
}

impl MenuCommand {
    fn offered_in(&self, edition: BuildVariant) -> bool {
        match self {
            Self::Workspace(
                command @ (WorkspaceCommand::Help(_) | WorkspaceCommand::ExportMessages),
            ) => command.offered_in(edition),
            command => command.feature().is_none_or(|feature| edition.has(feature)),
        }
    }

    fn feature(&self) -> Option<EditionFeature> {
        match self {
            // In a menu of the archive's list, Cut starts a move of entries,
            // and Copy and Paste make copies of them in the archive.
            Self::Workspace(WorkspaceCommand::Cut) => Some(EditionFeature::Renaming),
            Self::Workspace(WorkspaceCommand::Copy | WorkspaceCommand::Paste) => {
                Some(EditionFeature::Editing)
            }
            Self::Workspace(command) => command.feature(),
            Self::SetAutomaticEditorSaves { .. } => Some(EditionFeature::EditorChanges),
            Self::OpenFolder(_)
            | Self::OpenItem(_)
            | Self::OpenInDefaultApp(_)
            | Self::OpenArchive(_)
            | Self::OpenWith { .. }
            | Self::OpenWithOther(_)
            | Self::SetPreferredEditor { .. }
            | Self::ShowInfo
            | Self::ShowChecksum(_)
            | Self::SetInspectorFilenameEncoding { .. }
            | Self::ChooseEncoding { .. }
            | Self::SetExtractionPolicy { .. }
            | Self::ChooseExtractionConflict { .. }
            | Self::ChooseInForm { .. }
            | Self::Files(_)
            | Self::RecentArchive(_)
            | Self::AppleDouble(_) => None,
        }
    }
}

/// `entries` without the commands `edition` leaves out, the submenus that
/// held nothing else, and the separators they leave behind.
pub(super) fn offered(edition: BuildVariant, entries: Vec<MenuEntry>) -> Vec<MenuEntry> {
    let count = entries.len();
    let mut kept: Vec<MenuEntry> = entries
        .into_iter()
        .filter_map(|entry| match entry {
            MenuEntry::Item { ref command, .. } => command.offered_in(edition).then_some(entry),
            MenuEntry::Submenu {
                title,
                enabled,
                entries,
            } => {
                let was_empty = entries.is_empty();
                let entries = offered(edition, entries);
                (was_empty || !entries.is_empty()).then_some(MenuEntry::Submenu {
                    title,
                    enabled,
                    entries,
                })
            }
            MenuEntry::Separator => Some(entry),
        })
        .collect();
    if kept.len() != count {
        kept.dedup_by(|next, last| {
            matches!((next, last), (MenuEntry::Separator, MenuEntry::Separator))
        });
        if matches!(kept.first(), Some(MenuEntry::Separator)) {
            kept.remove(0);
        }
        if matches!(kept.last(), Some(MenuEntry::Separator)) {
            kept.pop();
        }
    }
    kept
}

/// Refuse a job that `edition` leaves out. No command of such an edition
/// starts one; this is the last check before the worker runs it.
pub(super) fn check(edition: BuildVariant, task: &Task) -> Result<(), ArchiveError> {
    use super::filename_review::FilenameTask;
    use super::recovery::RecoveryTask;
    use EditionFeature::{
        Automation, Conversion, Creating, Editing, EditorChanges, Passwords, ProtectedArchives,
        Renaming,
    };

    let allowed = match task {
        Task::PlanCreation { .. } | Task::CheckCreation { .. } | Task::Create { .. }
            if !edition.has(Creating) =>
        {
            false
        }
        Task::Recovery(RecoveryTask::Rebuild { .. } | RecoveryTask::Repair { .. }) => {
            edition.has(Creating)
        }
        Task::PlanCleanup { .. }
        | Task::PlanInputs { .. }
        | Task::Edit { .. }
        | Task::Save { .. }
        | Task::Filenames(FilenameTask::Apply { .. })
            if !edition.has(Editing) =>
        {
            false
        }
        Task::ReviewConversion(_) | Task::ConvertArchive(_) => edition.has(Conversion),
        Task::PrepareMessages { .. } | Task::ExportMessages { .. } => {
            edition != BuildVariant::UnpackerFree
        }
        Task::Unlock { .. } => edition.has(Passwords),
        Task::Filter { select, .. } => select.is_none() || edition.has(Automation),
        Task::PlanCreation { filter, preset, .. } => {
            (filter.is_none() && preset.is_none()) || edition.has(Automation)
        }
        Task::CheckCreation {
            options, encrypted, ..
        } => {
            edition.creates(options.format)
                && ((!encrypted && options.volumes().is_none()) || edition.has(ProtectedArchives))
        }
        Task::Create {
            options,
            encryption,
            after,
            ..
        } => {
            edition.creates(options.format)
                && ((encryption.is_none() && options.volumes().is_none())
                    || edition.has(ProtectedArchives))
                && (after.is_none() || edition.has(Automation))
        }
        Task::Extract { filter, after, .. } | Task::PreviewExtraction { filter, after, .. } => {
            (filter.is_none() && after.is_none()) || edition.has(Automation)
        }
        Task::PlanInputs { target, .. } => edition.updates(target.mode),
        Task::Edit { action, .. } => match action {
            EditAction::Rename { .. } | EditAction::Move { .. } => edition.has(Renaming),
            EditAction::Password(_) => edition.has(ProtectedArchives),
            EditAction::EditorReplacement(_) => edition.has(EditorChanges),
            EditAction::AddInputs(plan) => edition.updates(plan.mode),
            _ => true,
        },
        _ => true,
    };
    if allowed {
        return Ok(());
    }
    Err(ArchiveError::Unsupported(
        "this edition of ArcForge does not have this command".into(),
    ))
}

impl ArchiveWorkspace {
    /// The edition this window is: the one that was compiled. As that is a
    /// constant, the compiler leaves out what the edition does not have
    /// wherever the window asks [`Self::has`] first (#643). The tests start
    /// with the full one, also when they are compiled as another, and can
    /// choose another one.
    #[cfg(not(test))]
    #[inline(always)]
    pub fn edition(&self) -> BuildVariant {
        BuildVariant::CURRENT
    }

    #[cfg(test)]
    pub fn edition(&self) -> BuildVariant {
        self.edition
    }

    #[inline(always)]
    pub(super) fn has(&self, feature: EditionFeature) -> bool {
        self.edition().has(feature)
    }

    /// Whether this edition has `command`. A shell asks before it makes a
    /// menu item or a toolbar button for it.
    pub fn offers(&self, command: &WorkspaceCommand) -> bool {
        if *command == WorkspaceCommand::NewWindow && !self.managed_windows {
            return false;
        }
        command.offered_in(self.edition())
    }

    /// The menu items for the application chosen for a kind of file. One
    /// that only reads the file is not called an editor.
    pub(super) fn preferred_editor_titles(&self) -> (&'static str, &'static str) {
        if self.has(EditionFeature::EditorChanges) {
            ("Open in Preferred Editor", "Preferred Editor")
        } else {
            ("Open in Preferred App", "Preferred App")
        }
    }

    pub(super) fn offers_menu_command(&self, command: &MenuCommand) -> bool {
        command.offered_in(self.edition())
    }
}
