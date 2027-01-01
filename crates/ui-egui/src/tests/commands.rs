//! Every command is in a menu, and `docs/commands.md` lists the menus of
//! this system (#146).

use std::mem::discriminant;

use arcforge_core::archive::credentials::{MemoryStore, RememberedPasswords, StoreKind};

use arcforge_core::{BuildVariant, Edition, Level};

use super::*;
use crate::WorkspaceCommand as C;
use crate::forms::find_commands;

/// One row per command: its pattern, an example of it, why it has no menu
/// item when it has none, and the editions that have it. The match has no
/// wildcard, so a new command does not compile until it is listed here.
macro_rules! commands {
    ($($(#[$attr:meta])* $pattern:pat => $sample:expr, $reason:expr, $editions:expr;)*) => {
        fn outside_the_menus(command: &C) -> Option<&'static str> {
            match command { $($(#[$attr])* $pattern => $reason,)* }
        }
        fn editions(command: &C) -> &'static [Edition] {
            match command { $($(#[$attr])* $pattern => $editions,)* }
        }
        fn every_command() -> Vec<C> {
            vec![$($(#[$attr])* $sample,)*]
        }
    };
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
fn mount_key() -> arcforge_platform_fs::archive_folders::MountKey {
    arcforge_platform_fs::archive_folders::MountKey {
        id: 1,
        path: PathBuf::from("/example/archive-k8va7t"),
    }
}

const IN_A_MENU: Option<&str> = None;
const ONE_PER_PRESET: Option<&str> = Some("one for each preset the user saved");
const CUSTOMIZES_IN_PLACE: Option<&str> = if cfg!(target_os = "macos") {
    Some("AppKit customizes the toolbar in its own sheet")
} else {
    IN_A_MENU
};

/// The app for the Mac with this level (#1161).
const fn sold(level: Level) -> Edition {
    Edition {
        variant: BuildVariant::AppStore,
        level,
    }
}

const FULL: Edition = Edition {
    variant: BuildVariant::Full,
    level: Level::Ultimate,
};
/// The free build on GitHub.
const FREE: Edition = Edition {
    variant: BuildVariant::Free,
    level: Level::Free,
};
const SMALL: Edition = Edition {
    variant: BuildVariant::UnpackerFree,
    level: Level::Free,
};

const EVERY: &[Edition] = &[
    FULL,
    sold(Level::Ultimate),
    sold(Level::Pro),
    sold(Level::Free),
    FREE,
    SMALL,
];
/// The editions that create archives and open protected ones: all but ArcForge
/// Unpacker (#643).
const CREATORS: &[Edition] = &[
    FULL,
    sold(Level::Ultimate),
    sold(Level::Pro),
    sold(Level::Free),
    FREE,
];
/// What changes an archive, or does without asking what the user does by hand.
const PRO: &[Edition] = &[FULL, sold(Level::Ultimate), sold(Level::Pro)];
/// What only the special formats have.
const ULTIMATE: &[Edition] = &[FULL, sold(Level::Ultimate)];
const UNPACKER: &[Edition] = &[SMALL];
/// The apps of the Mac App Store.
const STORE: &[Edition] = &[
    sold(Level::Ultimate),
    sold(Level::Pro),
    sold(Level::Free),
    SMALL,
];

commands! {
    C::PortableCleanup => C::PortableCleanup, IN_A_MENU, PRO;
    C::NewArchive => C::NewArchive, IN_A_MENU, CREATORS;
    C::NewArchiveWith(_) => C::NewArchiveWith(PresetChoice::Nothing), ONE_PER_PRESET, PRO;
    C::ExtractWith(_) => C::ExtractWith(PresetChoice::Nothing), ONE_PER_PRESET, PRO;
    C::OpenPresetSettings => C::OpenPresetSettings, IN_A_MENU, PRO;
    C::OpenArchive => C::OpenArchive, IN_A_MENU, EVERY;
    #[cfg(target_os = "macos")]
    C::OpenRecentArchive(_) => C::OpenRecentArchive("/example/notes.zip".into()), Some("one per recent archive"), EVERY;
    C::OpenByPath => C::OpenByPath, IN_A_MENU, EVERY;
    C::OpenAs => C::OpenAs, IN_A_MENU, EVERY;
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    C::OpenAsFolder => C::OpenAsFolder, IN_A_MENU, if cfg!(target_os = "macos") { CREATORS } else { EVERY };
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    C::OpenMountedFolder(_) => C::OpenMountedFolder(mount_key()), Some("one per mounted archive"), EVERY;
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    C::UnmountArchive(_) => C::UnmountArchive(mount_key()), Some("one per mounted archive"), EVERY;
    #[cfg(target_os = "macos")]
    C::EjectArchiveByForce(_) => C::EjectArchiveByForce(mount_key()), Some("the answer when a program uses the folder"), EVERY;
    #[cfg(target_os = "macos")]
    C::StopFolderRead(..) => C::StopFolderRead(mount_key(), 1), Some("only while a program waits for a file"), EVERY;
    C::OpenAsInterpretation(_) => C::OpenAsInterpretation(String::new()), Some("Open As… asks for it"), EVERY;
    C::OpenSettings => C::OpenSettings, IN_A_MENU, EVERY;
    C::OpenToolbarSettings => C::OpenToolbarSettings, CUSTOMIZES_IN_PLACE, EVERY;
    C::OpenPlacesSettings => C::OpenPlacesSettings, IN_A_MENU, EVERY;
    C::ShowActivity => C::ShowActivity, IN_A_MENU, EVERY;
    C::FindCommand => C::FindCommand, IN_A_MENU, EVERY;
    C::ReviewSettingsFilenameFallback { .. } => C::ReviewSettingsFilenameFallback {
        generation: 0,
        choice: FilenameChoice::default(),
    }, Some("a button in Settings"), EVERY;
    C::ResetWorkspaceSettings => C::ResetWorkspaceSettings, Some("a button in Settings"), EVERY;
    C::ZipWriteLimits => C::ZipWriteLimits, IN_A_MENU, CREATORS;
    C::MacMetadata => C::MacMetadata, IN_A_MENU, CREATORS;
    C::CloseArchive => C::CloseArchive, IN_A_MENU, EVERY;
    C::CloseWindow => C::CloseWindow, Some("the native window close request"), EVERY;
    C::NewWindow => C::NewWindow, IN_A_MENU, EVERY;
    C::QuitApplication => C::QuitApplication, IN_A_MENU, EVERY;
    C::DeleteSelected => C::DeleteSelected, IN_A_MENU, PRO;
    C::RenameSelected => C::RenameSelected, IN_A_MENU, PRO;
    C::Undo => C::Undo, IN_A_MENU, EVERY;
    C::Redo => C::Redo, IN_A_MENU, EVERY;
    C::Save => C::Save, IN_A_MENU, PRO;
    C::SaveAs => C::SaveAs, IN_A_MENU, PRO;
    C::ConvertArchive => C::ConvertArchive, IN_A_MENU, PRO;
    C::ReopenArchive => C::ReopenArchive, IN_A_MENU, EVERY;
    C::FilenameEncoding => C::FilenameEncoding, IN_A_MENU, EVERY;
    C::ConvertFilenamesToUtf8 => C::ConvertFilenamesToUtf8, IN_A_MENU, PRO;
    C::ExportListing { .. } => C::ExportListing {
        scope: ListingScope::Archive,
        format: ListingFormat::Csv,
    }, IN_A_MENU, EVERY;
    C::ExportMessages => C::ExportMessages, IN_A_MENU, ULTIMATE;
    C::ExtractAll => C::ExtractAll, IN_A_MENU, EVERY;
    C::ExtractSelected => C::ExtractSelected, IN_A_MENU, EVERY;
    C::TestArchive => C::TestArchive, IN_A_MENU, EVERY;
    C::ArchivePassword => C::ArchivePassword, IN_A_MENU, PRO;
    C::ForgetRememberedPassword => C::ForgetRememberedPassword, IN_A_MENU, CREATORS;
    C::ForgetAllRememberedPasswords => C::ForgetAllRememberedPasswords, IN_A_MENU, CREATORS;
    C::RepairArchive => C::RepairArchive, IN_A_MENU, PRO;
    C::RebuildVolumes => C::RebuildVolumes, IN_A_MENU, PRO;
    C::PreviewSelected => C::PreviewSelected, IN_A_MENU, EVERY;
    C::OpenPreviewWindow => C::OpenPreviewWindow, IN_A_MENU, EVERY;
    C::BrowseImagesFullScreen => C::BrowseImagesFullScreen, IN_A_MENU, EVERY;
    C::SelectAllPreview => C::SelectAllPreview, Some("Edit > Select All in the Preview window"), EVERY;
    C::CopyPreview => C::CopyPreview, Some("Edit > Copy in the Preview window"), EVERY;
    #[cfg(target_os = "macos")]
    C::CopyInspectorHex => C::CopyInspectorHex, Some("Copy All Hex in the Inspector"), EVERY;
    #[cfg(target_os = "macos")]
    C::ToggleInspectorMetadata => C::ToggleInspectorMetadata, Some("disclosure in Information"), EVERY;
    C::ViewOutline => C::ViewOutline, IN_A_MENU, EVERY;
    C::ViewFlat => C::ViewFlat, IN_A_MENU, EVERY;
    C::ViewColumns => C::ViewColumns, IN_A_MENU, EVERY;
    C::ViewIcons => C::ViewIcons, IN_A_MENU, EVERY;
    C::ViewFlatList => C::ViewFlatList, IN_A_MENU, EVERY;
    C::ToggleLargeListIcons => C::ToggleLargeListIcons, IN_A_MENU, EVERY;
    C::ToggleFoldersFirst => C::ToggleFoldersFirst, IN_A_MENU, EVERY;
    C::SortBy(_) => C::SortBy(None), IN_A_MENU, EVERY;
    C::SortDescending(_) => C::SortDescending(true), IN_A_MENU, EVERY;
    C::ToggleColumn(_) => C::ToggleColumn(Column::ALL[1]), IN_A_MENU, EVERY;
    C::MoveColumn { .. } => C::MoveColumn {
        column: Column::Size,
        left: true,
    }, Some("the menu of a column heading"), EVERY;
    C::ToggleAutoSizeColumns => C::ToggleAutoSizeColumns, IN_A_MENU, EVERY;
    C::ToggleStagedChanges => C::ToggleStagedChanges, IN_A_MENU, PRO;
    C::ToggleDirectMode => C::ToggleDirectMode, IN_A_MENU, PRO;
    C::ToggleCollectMode => C::ToggleCollectMode, IN_A_MENU, PRO;
    C::NewArchiveFromCollection => C::NewArchiveFromCollection, IN_A_MENU, PRO;
    C::ClearCollection => C::ClearCollection, IN_A_MENU, PRO;
    C::GoBack => C::GoBack, IN_A_MENU, EVERY;
    C::GoForward => C::GoForward, IN_A_MENU, EVERY;
    C::OpenSelectedFolder => C::OpenSelectedFolder, IN_A_MENU, EVERY;
    C::GoToEnclosingFolder => C::GoToEnclosingFolder, IN_A_MENU, EVERY;
    C::ToggleFavorites => C::ToggleFavorites, IN_A_MENU, EVERY;
    C::ToggleInspector => C::ToggleInspector, IN_A_MENU, EVERY;
    C::ToggleDesktopToolbar => C::ToggleDesktopToolbar, IN_A_MENU, EVERY;
    #[cfg(windows)]
    C::ToggleDocumentFullScreen => C::ToggleDocumentFullScreen, IN_A_MENU, EVERY;
    C::SelectInspectorTab(_) => C::SelectInspectorTab(0), IN_A_MENU, EVERY;
    C::FocusSearch => C::FocusSearch, IN_A_MENU, EVERY;
    C::FocusFilesSearch => C::FocusFilesSearch, IN_A_MENU, EVERY;
    C::FocusPreviousPane => C::FocusPreviousPane, IN_A_MENU, EVERY;
    C::FocusNextPane => C::FocusNextPane, IN_A_MENU, EVERY;
    C::ToggleSearch => C::ToggleSearch, Some("the toolbar's form of Edit > Search Archive"), EVERY;
    C::SearchQuery(_) => C::SearchQuery(String::new()), Some("text typed in a search field"), EVERY;
    C::FilesSearchQuery(_) => C::FilesSearchQuery(String::new()), Some("text typed in a search field"), EVERY;
    C::RefreshSelectedPlace => C::RefreshSelectedPlace, IN_A_MENU, EVERY;
    C::SelectAll => C::SelectAll, IN_A_MENU, EVERY;
    C::ClearSelection => C::ClearSelection, IN_A_MENU, EVERY;
    C::ShowLevels => C::ShowLevels, Some("the menu of the app, when it has a store"), EVERY;
    C::SelectByFilter(_) => C::SelectByFilter(FilterStart::Last), IN_A_MENU, PRO;
    C::CancelOperation => C::CancelOperation, IN_A_MENU, EVERY;
    C::Cut => C::Cut, IN_A_MENU, EVERY;
    C::Copy => C::Copy, IN_A_MENU, EVERY;
    C::Paste => C::Paste, IN_A_MENU, EVERY;
    C::AddFiles(UpdateMode::AddReplace) => C::AddFiles(UpdateMode::AddReplace), IN_A_MENU, PRO;
    C::AddFiles(_) => C::AddFiles(UpdateMode::Freshen), IN_A_MENU, PRO;
    C::AddFolder(UpdateMode::AddReplace) => C::AddFolder(UpdateMode::AddReplace), IN_A_MENU, PRO;
    C::AddFolder(_) => C::AddFolder(UpdateMode::Synchronize), IN_A_MENU, PRO;
    C::NewFolder => C::NewFolder, IN_A_MENU, PRO;
    C::Appearance(_) => C::Appearance(Appearance::System), IN_A_MENU, EVERY;
    C::ToggleHiddenFiles => C::ToggleHiddenFiles, IN_A_MENU, EVERY;
    C::Help(HelpItem::CreatingArchives) => C::Help(HelpItem::CreatingArchives), IN_A_MENU, UNPACKER;
    C::Help(HelpItem::PrivacyPolicy) => C::Help(HelpItem::PrivacyPolicy), IN_A_MENU, STORE;
    C::Help(_) => C::Help(HelpItem::Documentation), IN_A_MENU, EVERY;
    C::MoveArchive(_) => C::MoveArchive(MoveTarget::Rename), IN_A_MENU, CREATORS;
}

/// The editions that have a page of Settings.
fn page_editions(page: SettingsPage) -> &'static [Edition] {
    use SettingsPage::{
        Advanced, Columns, Extracting, Filters, Formats, General, Opening, Passwords, Places,
        Presets, Saving, Toolbar,
    };
    match page {
        Filters | Presets => PRO,
        Saving | Passwords => CREATORS,
        General | Toolbar | Columns | Extracting | Opening | Formats | Places | Advanced => EVERY,
    }
}

#[test]
fn every_command_has_a_menu_item_or_a_reason_for_none() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_managed_windows();
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    workspace.set_archive_folders(|_, _, _, _| unreachable!(), |_, _| unreachable!());
    // Windows and Linux list the remembered passwords only with a store.
    workspace.set_credential_store(RememberedPasswords::new(Arc::new(MemoryStore::new(
        StoreKind::SecretService,
    ))));
    let found: Vec<C> = find_commands(&workspace.desktop_menus())
        .into_iter()
        .filter_map(|found| match found.command {
            MenuCommand::Workspace(command) => Some(command),
            _ => None,
        })
        .collect();
    let in_a_menu = |command: &C| {
        found
            .iter()
            .any(|item| discriminant(item) == discriminant(command))
    };
    let wrong: Vec<String> = every_command()
        .iter()
        .filter(|command| in_a_menu(command) == outside_the_menus(command).is_some())
        .map(|command| format!("{command:?}: {:?}", outside_the_menus(command)))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
    // Every form of a command that takes a choice is offered, not only one.
    for command in [
        C::FocusFilesSearch,
        C::AddFiles(UpdateMode::Freshen),
        C::AddFolder(UpdateMode::Synchronize),
        C::Appearance(Appearance::Dark),
        C::SelectInspectorTab(2),
        C::Help(HelpItem::RevealSettings),
        C::MoveArchive(MoveTarget::ChooseFolder),
        C::MoveArchive(MoveTarget::Trash),
    ] {
        assert!(found.contains(&command), "{command:?}");
    }
}

/// A store that is there and does nothing.
struct NoStore;

impl crate::Store for NoStore {
    fn show(&self, _: Option<crate::Wanted>) {}

    fn trial(&self) -> crate::Trial {
        crate::Trial::Over
    }
}

/// What an edition leaves out has no menu item, so the command search does not
/// find it either, and does nothing when a shell sends it anyway.
#[test]
fn each_edition_has_the_commands_the_table_gives_it() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_managed_windows();
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    workspace.set_archive_folders(|_, _, _, _| unreachable!(), |_, _| unreachable!());
    workspace.set_store(std::sync::Arc::new(NoStore));
    for &edition in EVERY {
        workspace.edition = edition;
        // The archive that is open would keep the level of the edition before.
        workspace.kept_level = Level::Free;
        let found = find_commands(&workspace.desktop_menus());
        let in_a_menu = |command: &C| {
            found
                .iter()
                .any(|found| found.command == MenuCommand::Workspace(command.clone()))
        };
        for command in every_command() {
            let has = editions(&command).contains(&edition);
            assert_eq!(workspace.offers(&command), has, "{edition:?} {command:?}");
            assert!(has || !in_a_menu(&command), "{edition:?} {command:?}");
        }
        for found in &found {
            let MenuCommand::Workspace(command) = &found.command else {
                continue;
            };
            assert!(
                editions(command).contains(&edition),
                "{edition:?}: {} › {}",
                found.menu,
                found.title
            );
        }
    }
}

/// A command that a level has can run whenever it can run with everything. The menu of
/// a row and of the list have some of their own.
#[test]
fn a_level_disables_none_of_the_commands_that_it_has() {
    use crate::row_menu::MenuEntry;
    fn read(entries: &[MenuEntry], found: &mut Vec<(MenuCommand, bool)>) {
        for entry in entries {
            match entry {
                MenuEntry::Item {
                    command, enabled, ..
                } => found.push((command.clone(), *enabled)),
                MenuEntry::Submenu { entries, .. } => read(entries, found),
                MenuEntry::Separator => {}
            }
        }
    }
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    drop(moving_workspace(&fixture, &context));
    let commands = |edition: Edition| {
        let mut workspace = ArchiveWorkspace {
            edition,
            ..ArchiveWorkspace::default()
        };
        workspace.open(fixture.path.clone(), &context);
        finish_job(&mut workspace);
        workspace.set_managed_windows();
        select_entry(&mut workspace, "notes.txt");
        let document = workspace.document.clone().unwrap();
        let entry = *workspace.selected_entries.first().unwrap();
        let mut found = Vec::new();
        for menu in [
            workspace.desktop_menus(),
            workspace.background_menu(),
            workspace.row_menu(&document, &RowKey::Entry(entry)),
        ] {
            // A context menu is filtered when it is shown.
            read(&crate::edition::offered(edition, menu), &mut found);
        }
        found
    };
    let full = commands(FULL);
    for &edition in EVERY {
        let less = commands(edition);
        assert!(less.len() > 60, "{edition:?}: {}", less.len());
        for (command, enabled) in less {
            let expected: Vec<_> = full
                .iter()
                .filter(|(other, _)| *other == command)
                .map(|(_, enabled)| *enabled)
                .collect();
            // Only ArcForge Unpacker points to ArcForge.
            if command == MenuCommand::Workspace(C::Help(HelpItem::CreatingArchives)) {
                assert_eq!(edition, SMALL);
                continue;
            }
            // Nor has the full edition the policy of the store's apps.
            if command == MenuCommand::Workspace(C::Help(HelpItem::PrivacyPolicy)) {
                assert!(edition.variant.is_sandboxed(), "{edition:?}");
                continue;
            }
            // The Edit menu has these for text in every edition.
            let only_text = match command {
                MenuCommand::Workspace(C::Copy) => edition == SMALL,
                MenuCommand::Workspace(C::Cut | C::Paste | C::Undo | C::Redo) => {
                    !edition.has(arcforge_core::EditionFeature::Editing)
                }
                _ => false,
            };
            assert!(
                expected.contains(&enabled) || only_text,
                "{edition:?} {command:?}: {enabled}, with everything {expected:?}"
            );
        }
    }
}

#[test]
fn each_edition_has_the_pages_of_settings_the_table_gives_it() {
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_credential_store(RememberedPasswords::new(Arc::new(MemoryStore::new(
        StoreKind::SecretService,
    ))));
    for &edition in EVERY {
        workspace.edition = edition;
        let expected: Vec<SettingsPage> = SettingsPage::ALL
            .into_iter()
            .filter(|page| page_editions(*page).contains(&edition))
            // macOS customizes its toolbar in another place.
            .filter(|page| *page != SettingsPage::Toolbar || !cfg!(target_os = "macos"))
            .collect();
        assert_eq!(workspace.settings_pages(), expected, "{edition:?}");
    }
}

/// The toolbar, its menus and the menus show one state: an item of the
/// menu bar is available exactly when the command runs.
#[test]
fn the_menus_follow_the_toolbar_state() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    let enabled = |workspace: &ArchiveWorkspace, command: &C| {
        find_commands(&workspace.desktop_menus())
            .into_iter()
            .find(|found| found.command == MenuCommand::Workspace(command.clone()))
            .unwrap_or_else(|| panic!("no item for {command:?}"))
            .enabled
    };
    let empty = ArchiveWorkspace::default();
    let mut workspace = opened_workspace(&fixture, &context);
    for step in 0..3 {
        if step == 1 {
            workspace.selected_entries = BTreeSet::from([0]);
        } else if step == 2 {
            workspace.edit(EditAction::Comment("A note".into()), &context);
            finish_job(&mut workspace);
        }
        for workspace in [&empty, &workspace] {
            let state = workspace.toolbar_state();
            for (command, expected) in [
                (C::GoToEnclosingFolder, state.can_go_to_enclosing_folder),
                (C::OpenSelectedFolder, state.can_open_selected_folder),
                (C::FocusPreviousPane, state.can_cycle_panes),
                (C::FocusNextPane, state.can_cycle_panes),
                (C::ExtractAll, state.can_extract_all),
                (C::ExtractSelected, state.can_extract_selected),
                (C::Save, state.can_save),
                (C::Undo, state.can_undo),
                (C::DeleteSelected, state.can_delete),
                (C::PreviewSelected, state.can_preview),
                (C::OpenPreviewWindow, state.can_open_preview_window),
                (C::BrowseImagesFullScreen, state.can_browse_images),
                (C::ClearSelection, state.can_clear_selection),
                (
                    C::SelectByFilter(FilterStart::Last),
                    state.can_select_by_filter,
                ),
                (C::RefreshSelectedPlace, state.can_refresh_files),
                (
                    C::MoveArchive(MoveTarget::ChooseFolder),
                    state.can_move_archive,
                ),
                (C::MoveArchive(MoveTarget::Trash), state.can_trash_archive),
            ] {
                assert_eq!(enabled(workspace, &command), expected, "{command:?}");
            }
        }
    }
}

#[cfg(any(windows, target_os = "linux"))]
fn shortcut_text(shortcut: &egui::KeyboardShortcut) -> String {
    let modifiers = egui::ModifierNames::NAMES.format(&shortcut.modifiers, false);
    let key = shortcut.logical_key;
    let key = match key {
        egui::Key::ArrowLeft => "Left",
        egui::Key::ArrowRight => "Right",
        egui::Key::ArrowUp => "Up",
        egui::Key::ArrowDown => "Down",
        egui::Key::Comma => ",",
        _ => key.name(),
    };
    if modifiers.is_empty() {
        key.to_owned()
    } else {
        format!("{modifiers}+{key}")
    }
}

/// The macOS menu bar is AppKit's; its test is in `arcforge-platform-macos`.
#[cfg(any(windows, target_os = "linux"))]
#[test]
fn commands_document_lists_the_menus_of_this_system() {
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_managed_windows();
    #[cfg(any(windows, target_os = "linux"))]
    workspace.set_archive_folders(|_, _, _, _| unreachable!(), |_, _| unreachable!());
    #[cfg(windows)]
    let commands = find_commands(&workspace.desktop_menus());
    #[cfg(target_os = "linux")]
    let commands = {
        use crate::desktop_menu::SettingsMenu;

        // Both editions of the menu bar go in one table even when the
        // generator runs without a desktop session.
        let mut entries = find_commands(&workspace.menus_for_session(false, SettingsMenu::Edit));
        let settings = MenuCommand::Workspace(C::OpenSettings);
        let preferences = entries.iter_mut().find(|f| f.command == settings).unwrap();
        preferences.menu.push_str(" (except Plasma)");
        let mut configure =
            find_commands(&workspace.menus_for_session(false, SettingsMenu::Plasma))
                .into_iter()
                .find(|f| f.command == settings)
                .unwrap();
        configure.menu.push_str(" (Plasma)");
        let help = entries.iter().position(|f| f.menu == "Help").unwrap();
        entries.insert(help, configure);
        entries
    };
    let rows: String = commands
        .iter()
        // These depend on the folders of the computer.
        .filter(|found| {
            !matches!(
                found.command,
                MenuCommand::Workspace(C::MoveArchive(MoveTarget::Place(_)))
            )
        })
        .map(|found| {
            format!(
                "| {} | {} | {} |\n",
                found.menu,
                found.title,
                found
                    .shortcut
                    .as_ref()
                    .map(shortcut_text)
                    .unwrap_or_default()
            )
        })
        .collect();
    let system = if cfg!(windows) { "windows" } else { "linux" };
    let table = format!("\n| Menu | Command | Shortcut |\n| --- | --- | --- |\n{rows}\n");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/commands.md");
    let document = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
    let start = format!("<!-- commands: {system} -->\n");
    let from = document.find(&start).expect("the section of this system") + start.len();
    let to = from + document[from..].find("<!-- end -->").expect("its end");
    if std::env::var_os("ARCFORGE_UPDATE_COMMAND_DOCS").is_some() {
        let updated = format!("{}{table}{}", &document[..from], &document[to..]);
        fs::write(&path, updated).unwrap();
    } else {
        assert_eq!(
            &document[from..to],
            table,
            "docs/commands.md is out of date; run this test with ARCFORGE_UPDATE_COMMAND_DOCS=1"
        );
    }
}

#[test]
#[cfg(windows)]
fn windows_document_commands_show_about_and_toggle_the_current_viewport() {
    use std::{cell::RefCell, rc::Rc};
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let commands = find_commands(&workspace.desktop_menus());
    let command = |menu: &str, title: &str| {
        let item = commands
            .iter()
            .find(|f| f.menu == menu && f.title == title)
            .unwrap_or_else(|| panic!("missing {menu} > {title}"));
        assert!(item.enabled);
        let MenuCommand::Workspace(command) = &item.command else {
            panic!()
        };
        command.clone()
    };
    let about = command("Help", "About ArcForge");
    let full = command("View", "Enter full screen");
    assert!(commands.iter().any(|f| {
        f.command == MenuCommand::Workspace(full.clone())
            && f.shortcut
                == Some(egui::KeyboardShortcut::new(
                    egui::Modifiers::NONE,
                    egui::Key::F11,
                ))
    }));
    let alerts = Rc::new(RefCell::new(Vec::new()));
    workspace.set_native_alerts(Box::new({
        let alerts = alerts.clone();
        move |alert, _| {
            alerts.borrow_mut().push(alert);
            Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
        }
    }));
    let before = workspace.status.clone();
    workspace.dispatch_command(about, &context);
    workspace.service_help_dialog(&NoNativeParent, &context);
    let alerts = alerts.borrow();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].question, "About ArcForge");
    assert!(
        alerts[0]
            .detail
            .contains(arcforge_core::application_info().version)
    );
    assert!(
        alerts[0]
            .detail
            .contains(workspace.edition_now().level.product())
    );
    assert!(alerts[0].actions.is_empty());
    assert_eq!(workspace.status, before);

    for active in [false, true] {
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .fullscreen = Some(active);
        let mut output = context.run_ui(input, |ui| {
            workspace.dispatch_command(full.clone(), ui.ctx());
        });
        output.textures_delta.clear();
        assert!(
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::Fullscreen(value) if *value != active))
        );
    }
}

#[test]
#[cfg(windows)]
fn about_returns_to_the_caption_query_after_a_modal_frame() {
    use std::task::Poll;

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let search = egui::Id::unique("archive_search");
    workspace.query = "notes".into();
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        ui.add(egui::TextEdit::singleline(&mut workspace.query).id(search))
            .request_focus();
    });
    output.textures_delta.clear();
    assert_eq!(context.memory(|m| m.focused()), Some(search));
    workspace.set_native_alerts(Box::new(|_, _| {
        let mut first = true;
        Box::pin(std::future::poll_fn(move |_| {
            if std::mem::take(&mut first) {
                Poll::Pending
            } else {
                Poll::Ready(NativeAlertAnswer::Cancel)
            }
        }))
    }));
    workspace.dispatch_command(C::Help(HelpItem::About), &context);
    workspace.service_help_dialog(&NoNativeParent, &context);
    assert!(workspace.help_dialog_on_screen());
    // While the system dialog owns input, the disabled editor loses focus.
    context.memory_mut(|m| m.surrender_focus(search));
    workspace.service_help_dialog(&NoNativeParent, &context);
    assert!(!workspace.help_dialog_on_screen());
    assert_eq!(context.memory(|m| m.focused()), Some(search));
    assert_eq!(workspace.query, "notes");
}
