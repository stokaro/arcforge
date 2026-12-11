//! What this edition of the app offers: one set of features in the core
//! ([`BuildVariant::has`]), asked here for every command. What an edition
//! leaves out has no menu item and does nothing when it is reached another
//! way; docs/decisions/build-variants.md says what that is.

use arcforge_core::archive::{ArchiveError, UpdateMode};
use arcforge_core::{BuildVariant, EditionFeature};

use super::edits::EditAction;
use super::jobs::Task;
use super::row_menu::{MenuCommand, MenuEntry};
use super::{ArchiveWorkspace, WorkspaceCommand};

impl WorkspaceCommand {
    /// The feature this command is a part of, or `None` for a command that
    /// every edition has.
    fn feature(&self) -> Option<EditionFeature> {
        Some(match self {
            Self::NewArchiveWith(_)
            | Self::ExtractWith(_)
            | Self::OpenPresetSettings
            | Self::SelectByFilter(_) => EditionFeature::Automation,
            Self::RenameSelected => EditionFeature::Renaming,
            Self::AddFiles(mode) | Self::AddFolder(mode) if *mode != UpdateMode::AddReplace => {
                EditionFeature::UpdateFromDisk
            }
            // Rename…, Move To… and the Trash of the archive's own file
            // change nothing inside it. Cut also edits text.
            Self::MoveArchive(_)
            | Self::Cut
            | Self::AddFiles(_)
            | Self::AddFolder(_)
            | Self::PortableCleanup
            | Self::NewArchive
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
            | Self::ZipWriteLimits
            | Self::MacMetadata
            | Self::CloseArchive
            | Self::CloseWindow
            | Self::DeleteSelected
            | Self::Undo
            | Self::Redo
            | Self::Save
            | Self::SaveAs
            | Self::ReopenArchive
            | Self::FilenameEncoding
            | Self::ConvertFilenamesToUtf8
            | Self::ExportListing { .. }
            | Self::ExtractAll
            | Self::ExtractSelected
            | Self::TestArchive
            | Self::ForgetRememberedPassword
            | Self::ForgetAllRememberedPasswords
            | Self::RepairArchive
            | Self::RebuildVolumes
            | Self::PreviewSelected
            | Self::OpenPreviewWindow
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
            | Self::ToggleStagedChanges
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
            | Self::NewFolder
            | Self::Appearance(_)
            | Self::ToggleHiddenFiles
            | Self::Help(_) => return None,
        })
    }
}

impl MenuCommand {
    fn feature(&self) -> Option<EditionFeature> {
        match self {
            // In a menu of the archive's list, Cut starts a move of entries.
            Self::Workspace(WorkspaceCommand::Cut) => Some(EditionFeature::Renaming),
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
            MenuEntry::Item { ref command, .. } => command
                .feature()
                .is_none_or(|feature| edition.has(feature))
                .then_some(entry),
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
    use EditionFeature::{Automation, EditorChanges, ProtectedArchives, Renaming};

    let allowed = match task {
        Task::Filter { select, .. } => select.is_none() || edition.has(Automation),
        Task::PlanCreation { filter, preset, .. } => {
            (filter.is_none() && preset.is_none()) || edition.has(Automation)
        }
        Task::CheckCreation {
            options, encrypted, ..
        } => edition.creates(options.format) && (!encrypted || edition.has(ProtectedArchives)),
        Task::Create {
            options,
            encryption,
            after,
            ..
        } => {
            edition.creates(options.format)
                && (encryption.is_none() || edition.has(ProtectedArchives))
                && (after.is_none() || edition.has(Automation))
        }
        Task::Extract { filter, after, .. } | Task::PreviewExtraction { filter, after, .. } => {
            (filter.is_none() && after.is_none()) || edition.has(Automation)
        }
        Task::PlanInputs { target, .. } => edition.updates(target.mode),
        Task::Edit { action, .. } => match action {
            EditAction::Rename { .. } | EditAction::Move { .. } => edition.has(Renaming),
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
    /// The edition this window is. The tests start with the full one, also
    /// when they are compiled as another.
    pub(super) const EDITION: BuildVariant = if cfg!(test) {
        BuildVariant::Full
    } else {
        BuildVariant::CURRENT
    };

    pub fn edition(&self) -> BuildVariant {
        self.edition
    }

    pub(super) fn has(&self, feature: EditionFeature) -> bool {
        self.edition.has(feature)
    }

    /// Whether this edition has `command`. A shell asks before it makes a
    /// menu item or a toolbar button for it.
    pub fn offers(&self, command: &WorkspaceCommand) -> bool {
        command.feature().is_none_or(|feature| self.has(feature))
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
        command.feature().is_none_or(|feature| self.has(feature))
    }
}
