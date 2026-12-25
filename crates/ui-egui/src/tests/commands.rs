//! Every command is in a menu, and `docs/commands.md` lists the menus of
//! this system (#146).

use std::mem::discriminant;

use arcforge_core::archive::credentials::{MemoryStore, RememberedPasswords, StoreKind};

use arcforge_core::BuildVariant;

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
        fn editions(command: &C) -> &'static [BuildVariant] {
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

const EVERY: &[BuildVariant] = &[
    BuildVariant::Full,
    BuildVariant::AppStore,
    BuildVariant::Free,
    BuildVariant::UnpackerFree,
];
/// The editions that create and change archives and open protected ones:
/// all but ArcForge Unpacker Free (#643).
const WRITERS: &[BuildVariant] = &[
    BuildVariant::Full,
    BuildVariant::AppStore,
    BuildVariant::Free,
];
/// Left out of the free macOS edition (#784).
const PAID: &[BuildVariant] = &[BuildVariant::Full, BuildVariant::AppStore];
const UNPACKER: &[BuildVariant] = &[BuildVariant::UnpackerFree];

commands! {
    C::PortableCleanup => C::PortableCleanup, IN_A_MENU, WRITERS;
    C::NewArchive => C::NewArchive, IN_A_MENU, WRITERS;
    C::NewArchiveWith(_) => C::NewArchiveWith(PresetChoice::Nothing), ONE_PER_PRESET, PAID;
    C::ExtractWith(_) => C::ExtractWith(PresetChoice::Nothing), ONE_PER_PRESET, PAID;
    C::OpenPresetSettings => C::OpenPresetSettings, IN_A_MENU, PAID;
    C::OpenArchive => C::OpenArchive, IN_A_MENU, EVERY;
    C::OpenByPath => C::OpenByPath, IN_A_MENU, EVERY;
    C::OpenAs => C::OpenAs, IN_A_MENU, EVERY;
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    C::OpenAsFolder => C::OpenAsFolder, IN_A_MENU, if cfg!(target_os = "macos") { WRITERS } else { EVERY };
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
    C::ZipWriteLimits => C::ZipWriteLimits, IN_A_MENU, WRITERS;
    C::MacMetadata => C::MacMetadata, IN_A_MENU, WRITERS;
    C::CloseArchive => C::CloseArchive, IN_A_MENU, EVERY;
    C::CloseWindow => C::CloseWindow, Some("the native window close request"), EVERY;
    C::NewWindow => C::NewWindow, IN_A_MENU, EVERY;
    C::QuitApplication => C::QuitApplication, IN_A_MENU, EVERY;
    C::DeleteSelected => C::DeleteSelected, IN_A_MENU, WRITERS;
    C::RenameSelected => C::RenameSelected, IN_A_MENU, PAID;
    C::Undo => C::Undo, IN_A_MENU, EVERY;
    C::Redo => C::Redo, IN_A_MENU, EVERY;
    C::Save => C::Save, IN_A_MENU, WRITERS;
    C::SaveAs => C::SaveAs, IN_A_MENU, WRITERS;
    C::ConvertArchive => C::ConvertArchive, IN_A_MENU, PAID;
    C::ReopenArchive => C::ReopenArchive, IN_A_MENU, EVERY;
    C::FilenameEncoding => C::FilenameEncoding, IN_A_MENU, EVERY;
    C::ConvertFilenamesToUtf8 => C::ConvertFilenamesToUtf8, IN_A_MENU, WRITERS;
    C::ExportListing { .. } => C::ExportListing {
        scope: ListingScope::Archive,
        format: ListingFormat::Csv,
    }, IN_A_MENU, EVERY;
    C::ExportMessages => C::ExportMessages, IN_A_MENU, WRITERS;
    C::ExtractAll => C::ExtractAll, IN_A_MENU, EVERY;
    C::ExtractSelected => C::ExtractSelected, IN_A_MENU, EVERY;
    C::TestArchive => C::TestArchive, IN_A_MENU, EVERY;
    C::ArchivePassword => C::ArchivePassword, IN_A_MENU, PAID;
    C::ForgetRememberedPassword => C::ForgetRememberedPassword, IN_A_MENU, WRITERS;
    C::ForgetAllRememberedPasswords => C::ForgetAllRememberedPasswords, IN_A_MENU, WRITERS;
    C::RepairArchive => C::RepairArchive, IN_A_MENU, WRITERS;
    C::RebuildVolumes => C::RebuildVolumes, IN_A_MENU, WRITERS;
    C::PreviewSelected => C::PreviewSelected, IN_A_MENU, EVERY;
    C::OpenPreviewWindow => C::OpenPreviewWindow, IN_A_MENU, EVERY;
    C::BrowseImagesFullScreen => C::BrowseImagesFullScreen, IN_A_MENU, EVERY;
    C::SelectAllPreview => C::SelectAllPreview, Some("Edit > Select All in the Preview window"), EVERY;
    C::CopyPreview => C::CopyPreview, Some("Edit > Copy in the Preview window"), EVERY;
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
    C::ToggleStagedChanges => C::ToggleStagedChanges, IN_A_MENU, WRITERS;
    C::ToggleDirectMode => C::ToggleDirectMode, IN_A_MENU, WRITERS;
    C::ToggleCollectMode => C::ToggleCollectMode, IN_A_MENU, PAID;
    C::NewArchiveFromCollection => C::NewArchiveFromCollection, IN_A_MENU, PAID;
    C::ClearCollection => C::ClearCollection, IN_A_MENU, PAID;
    C::GoBack => C::GoBack, IN_A_MENU, EVERY;
    C::GoForward => C::GoForward, IN_A_MENU, EVERY;
    C::OpenSelectedFolder => C::OpenSelectedFolder, IN_A_MENU, EVERY;
    C::GoToEnclosingFolder => C::GoToEnclosingFolder, IN_A_MENU, EVERY;
    C::ToggleFavorites => C::ToggleFavorites, IN_A_MENU, EVERY;
    C::ToggleInspector => C::ToggleInspector, IN_A_MENU, EVERY;
    C::ToggleDesktopToolbar => C::ToggleDesktopToolbar, IN_A_MENU, EVERY;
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
    C::SelectByFilter(_) => C::SelectByFilter(FilterStart::Last), IN_A_MENU, PAID;
    C::CancelOperation => C::CancelOperation, IN_A_MENU, EVERY;
    C::Cut => C::Cut, IN_A_MENU, EVERY;
    C::Copy => C::Copy, IN_A_MENU, EVERY;
    C::Paste => C::Paste, IN_A_MENU, EVERY;
    C::AddFiles(UpdateMode::AddReplace) => C::AddFiles(UpdateMode::AddReplace), IN_A_MENU, WRITERS;
    C::AddFiles(_) => C::AddFiles(UpdateMode::Freshen), IN_A_MENU, PAID;
    C::AddFolder(UpdateMode::AddReplace) => C::AddFolder(UpdateMode::AddReplace), IN_A_MENU, WRITERS;
    C::AddFolder(_) => C::AddFolder(UpdateMode::Synchronize), IN_A_MENU, PAID;
    C::NewFolder => C::NewFolder, IN_A_MENU, WRITERS;
    C::Appearance(_) => C::Appearance(Appearance::System), IN_A_MENU, EVERY;
    C::ToggleHiddenFiles => C::ToggleHiddenFiles, IN_A_MENU, EVERY;
    C::Help(HelpItem::CreatingArchives) => C::Help(HelpItem::CreatingArchives), IN_A_MENU, UNPACKER;
    C::Help(_) => C::Help(HelpItem::Documentation), IN_A_MENU, EVERY;
    C::MoveArchive(_) => C::MoveArchive(MoveTarget::Rename), IN_A_MENU, WRITERS;
}

/// The editions that have a page of Settings.
fn page_editions(page: SettingsPage) -> &'static [BuildVariant] {
    use SettingsPage::{
        Advanced, Columns, Extracting, Filters, Formats, General, Opening, Passwords, Places,
        Presets, Saving, Toolbar,
    };
    match page {
        Filters | Presets => PAID,
        Saving | Passwords => WRITERS,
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
    for &edition in EVERY {
        workspace.edition = edition;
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
