//! What this edition of the app offers: one set of features in the core
//! ([`Edition::has`]), asked here for every command. What an edition leaves out,
//! for its variant or for the level that the user has (#1161), has no menu item and
//! does nothing when it is reached another way; docs/decisions/levels.md and
//! docs/decisions/build-variants.md say what that is.

use arcforge_core::archive::{ArchiveCapability, ArchiveError, UpdateMode};
use arcforge_core::{BuildVariant, Edition, EditionFeature, Level};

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
            #[cfg(target_os = "macos")]
            Self::OpenRecentArchive(_) | Self::CopyInspectorHex | Self::ToggleInspectorMetadata => {
                return None;
            }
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
            Self::RepairArchive | Self::RebuildVolumes => EditionFeature::Repair,
            Self::NewArchive | Self::ZipWriteLimits | Self::MacMetadata => EditionFeature::Creating,
            Self::AddFiles(_)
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
            #[cfg(windows)]
            Self::ToggleDocumentFullScreen => return None,
            // Cut, Copy, Paste, Undo and Redo also edit text.
            Self::Cut
            | Self::MoveArchive(_)
            | Self::Undo
            | Self::Redo
            | Self::OpenArchive
            | Self::OpenByPath
            | Self::OpenAs
            | Self::OpenAsInterpretation(_)
            | Self::OpenSettings
            | Self::ShowLevels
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
    pub(crate) fn offered_in(&self, edition: Edition) -> bool {
        match self {
            // The small edition does not offer what it can never do.
            #[cfg(target_os = "macos")]
            Self::OpenAsFolder => !is_unpacker(edition),
            Self::ExportMessages => reads_mail(edition),
            // Rename…, Move To… and the Trash change where the file of the archive is
            // and nothing in it. ArcForge Unpacker leaves the file alone.
            Self::MoveArchive(_) => !is_unpacker(edition),
            // The pointer to ArcForge is only in an edition that creates
            // no archive.
            Self::Help(HelpItem::CreatingArchives) => !edition.has(EditionFeature::Creating),
            // The other editions have no policy of their own.
            Self::Help(HelpItem::PrivacyPolicy) => edition.variant.is_sandboxed(),
            command => command.feature().is_none_or(|feature| edition.has(feature)),
        }
    }
}

/// Whether this is ArcForge Unpacker (#643), which has less than the free level: no mail,
/// no Copy and drag of files to other apps, and nothing that moves the archive's file.
/// None of these changes an archive, so no feature of a level stands for them.
const fn is_unpacker(edition: Edition) -> bool {
    matches!(edition.variant, BuildVariant::UnpackerFree)
}

/// Mailboxes and mail files are special formats, and ArcForge Unpacker has none of
/// their readers.
fn reads_mail(edition: Edition) -> bool {
    !is_unpacker(edition) && edition.level.includes(Level::Ultimate)
}

impl MenuCommand {
    fn offered_in(&self, edition: Edition) -> bool {
        match self {
            // In a menu of the archive's list, Cut starts a move of entries, Paste adds
            // some, and Copy also hands files to other apps, as an extraction does.
            Self::Workspace(WorkspaceCommand::Cut) => edition.has(EditionFeature::Renaming),
            Self::Workspace(WorkspaceCommand::Paste) => edition.has(EditionFeature::Editing),
            Self::Workspace(WorkspaceCommand::Copy) => !is_unpacker(edition),
            Self::Workspace(command) => command.offered_in(edition),
            Self::ReviewPreset(_) => edition.has(EditionFeature::Automation),
            Self::SetAutomaticEditorSaves { .. } => edition.has(EditionFeature::EditorChanges),
            Self::OpenFolder(_)
            | Self::RevisitFolder { .. }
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
            | Self::ExtractTo(_)
            | Self::ExtractResults
            | Self::RecentArchive(_)
            | Self::AppleDouble(_) => true,
        }
    }
}

/// The part of the app that an operation on the open archive belongs to, or `None` for
/// one that every edition has.
const fn operation_feature(operation: ArchiveCapability) -> Option<EditionFeature> {
    match operation {
        ArchiveCapability::Delete
        | ArchiveCapability::EditComment
        | ArchiveCapability::NewFolder
        | ArchiveCapability::AddFiles
        | ArchiveCapability::CopyEntries
        | ArchiveCapability::ConvertFilenames
        | ArchiveCapability::SaveCopy
        | ArchiveCapability::ReplaceArchive => Some(EditionFeature::Editing),
        ArchiveCapability::Rename => Some(EditionFeature::Renaming),
        ArchiveCapability::ChangePassword => Some(EditionFeature::ProtectedArchives),
        ArchiveCapability::Repair => Some(EditionFeature::Repair),
        ArchiveCapability::Create => Some(EditionFeature::Creating),
        ArchiveCapability::List
        | ArchiveCapability::Info
        | ArchiveCapability::Preview
        | ArchiveCapability::Extract
        | ArchiveCapability::TransformedExport
        | ArchiveCapability::Test
        | ArchiveCapability::Hash
        | ArchiveCapability::ReinterpretNames => None,
    }
}

/// `entries` without the commands `edition` leaves out, the submenus that
/// held nothing else, and the separators they leave behind.
pub(super) fn offered(edition: Edition, entries: Vec<MenuEntry>) -> Vec<MenuEntry> {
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
pub(super) fn check(edition: Edition, task: &Task) -> Result<(), ArchiveError> {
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
            edition.has(EditionFeature::Repair)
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
        Task::PrepareMessages { .. } | Task::ExportMessages { .. } => reads_mail(edition),
        Task::Unlock { .. } => edition.has(Passwords),
        Task::Filter { select, .. } => select.is_none() || edition.has(Automation),
        Task::PlanCreation { filter, .. } => filter.is_none() || edition.has(Automation),
        Task::CheckCreation {
            options, encrypted, ..
        } => {
            edition.creates(options.format)
                && ((!encrypted && options.volumes().is_none()) || edition.has(ProtectedArchives))
        }
        Task::Create {
            options,
            protection,
            after,
            ..
        } => {
            edition.creates(options.format)
                && ((!protection.is_asked() && options.volumes().is_none())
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
    /// The app as it is now: the variant that was compiled, which is a constant, and
    /// the level that the user has. The tests start with everything, also when they
    /// are compiled as another variant, and can choose another edition.
    #[cfg(not(test))]
    #[inline(always)]
    pub(super) fn edition_now(&self) -> Edition {
        Edition::now()
    }

    #[cfg(test)]
    pub(super) fn edition_now(&self) -> Edition {
        self.edition
    }

    /// The edition this window works as. An open archive keeps what it had when the
    /// level goes down, so its staged changes can still be saved. As the variant is
    /// a constant, the compiler leaves out what it does not have wherever the window
    /// asks [`Self::has`] first (#643).
    #[inline(always)]
    pub fn edition(&self) -> Edition {
        let now = self.edition_now();
        Edition {
            level: now.level.max(self.kept_level),
            ..now
        }
    }

    /// Note the level that the open archive has, once a frame and when it opens. It
    /// only rises until the archive is closed.
    pub(super) fn keep_level(&mut self) {
        if self.document.is_some() {
            self.kept_level = self.kept_level.max(self.edition_now().level);
        } else if !self.opens_a_document() {
            self.kept_level = Level::Free;
        }
    }

    fn opens_a_document(&self) -> bool {
        let opening = self.opening_document.as_ref();
        opening.is_some_and(|(ticket, _)| self.current == Some(*ticket))
    }

    /// Tell the parts of the bundle that run by themselves, such as Quick Look, when
    /// the level is another one.
    pub(super) fn follow_level(&mut self, context: &egui::Context) {
        let revision = arcforge_core::level::revision();
        if self.seen_level != revision {
            self.seen_level = revision;
            self.save_setting(super::preferences::Change::Refresh, context);
        }
    }

    #[inline(always)]
    pub(super) fn has(&self, feature: EditionFeature) -> bool {
        self.edition().has(feature)
    }

    #[inline(always)]
    pub(super) fn is_unpacker(&self) -> bool {
        is_unpacker(self.edition())
    }

    /// Whether the open archive can do `operation`, and this edition has it. The archive
    /// itself knows no editions.
    #[inline(always)]
    pub(super) fn supports(&self, operation: ArchiveCapability) -> bool {
        operation_feature(operation).is_none_or(|feature| self.has(feature))
            && self
                .document
                .as_ref()
                .is_some_and(|document| document.snapshot.capabilities().supports(operation))
    }

    /// Whether this edition has `command`. A shell asks before it makes a
    /// menu item or a toolbar button for it.
    pub fn offers(&self, command: &WorkspaceCommand) -> bool {
        if *command == WorkspaceCommand::NewWindow && !self.managed_windows {
            return false;
        }
        if *command == WorkspaceCommand::ShowLevels && self.store.is_none() {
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
