//! Every command is in a menu, and `docs/commands.md` lists the menus of
//! this system (#146).

use std::mem::discriminant;

use arcforge_core::archive::credentials::{MemoryStore, RememberedPasswords, StoreKind};

use super::*;
use crate::WorkspaceCommand as C;
use crate::forms::find_commands;

/// One row per command: its pattern, an example of it, and why it has no
/// menu item when it has none. The match has no wildcard, so a new command
/// does not compile until it is listed here.
macro_rules! commands {
    ($($pattern:pat => $sample:expr, $reason:expr;)*) => {
        fn outside_the_menus(command: &C) -> Option<&'static str> {
            match command { $($pattern => $reason,)* }
        }
        fn every_command() -> Vec<C> {
            vec![$($sample,)*]
        }
    };
}

const IN_A_MENU: Option<&str> = None;
const ONE_PER_PRESET: Option<&str> = Some("one for each preset the user saved");
const CUSTOMIZES_IN_PLACE: Option<&str> = if cfg!(target_os = "macos") {
    Some("AppKit customizes the toolbar in its own sheet")
} else {
    IN_A_MENU
};

commands! {
    C::PortableCleanup => C::PortableCleanup, IN_A_MENU;
    C::NewArchive => C::NewArchive, IN_A_MENU;
    C::NewArchiveWith(_) => C::NewArchiveWith(PresetChoice::Nothing), ONE_PER_PRESET;
    C::ExtractWith(_) => C::ExtractWith(PresetChoice::Nothing), ONE_PER_PRESET;
    C::OpenPresetSettings => C::OpenPresetSettings, IN_A_MENU;
    C::OpenArchive => C::OpenArchive, IN_A_MENU;
    C::OpenByPath => C::OpenByPath, IN_A_MENU;
    C::OpenAs => C::OpenAs, IN_A_MENU;
    C::OpenAsInterpretation(_) => C::OpenAsInterpretation(String::new()), Some("Open As… asks for it");
    C::OpenSettings => C::OpenSettings, IN_A_MENU;
    C::OpenToolbarSettings => C::OpenToolbarSettings, CUSTOMIZES_IN_PLACE;
    C::OpenPlacesSettings => C::OpenPlacesSettings, IN_A_MENU;
    C::ShowActivity => C::ShowActivity, IN_A_MENU;
    C::FindCommand => C::FindCommand, IN_A_MENU;
    C::ReviewSettingsFilenameFallback { .. } => C::ReviewSettingsFilenameFallback {
        generation: 0,
        choice: FilenameChoice::default(),
    }, Some("a button in Settings");
    C::ResetWorkspaceSettings => C::ResetWorkspaceSettings, Some("a button in Settings");
    C::ZipWriteLimits => C::ZipWriteLimits, IN_A_MENU;
    C::MacMetadata => C::MacMetadata, IN_A_MENU;
    C::CloseArchive => C::CloseArchive, IN_A_MENU;
    C::CloseWindow => C::CloseWindow, IN_A_MENU;
    C::DeleteSelected => C::DeleteSelected, IN_A_MENU;
    C::RenameSelected => C::RenameSelected, IN_A_MENU;
    C::Undo => C::Undo, IN_A_MENU;
    C::Redo => C::Redo, IN_A_MENU;
    C::Save => C::Save, IN_A_MENU;
    C::SaveAs => C::SaveAs, IN_A_MENU;
    C::ConvertArchive => C::ConvertArchive, IN_A_MENU;
    C::ReopenArchive => C::ReopenArchive, IN_A_MENU;
    C::FilenameEncoding => C::FilenameEncoding, IN_A_MENU;
    C::ConvertFilenamesToUtf8 => C::ConvertFilenamesToUtf8, IN_A_MENU;
    C::ExportListing { .. } => C::ExportListing {
        scope: ListingScope::Archive,
        format: ListingFormat::Csv,
    }, IN_A_MENU;
    C::ExtractAll => C::ExtractAll, IN_A_MENU;
    C::ExtractSelected => C::ExtractSelected, IN_A_MENU;
    C::TestArchive => C::TestArchive, IN_A_MENU;
    C::ArchivePassword => C::ArchivePassword, IN_A_MENU;
    C::ForgetRememberedPassword => C::ForgetRememberedPassword, IN_A_MENU;
    C::ForgetAllRememberedPasswords => C::ForgetAllRememberedPasswords, IN_A_MENU;
    C::RepairArchive => C::RepairArchive, IN_A_MENU;
    C::RebuildVolumes => C::RebuildVolumes, IN_A_MENU;
    C::PreviewSelected => C::PreviewSelected, IN_A_MENU;
    C::OpenPreviewWindow => C::OpenPreviewWindow, IN_A_MENU;
    C::SelectAllPreview => C::SelectAllPreview, Some("Edit > Select All in the Preview window");
    C::CopyPreview => C::CopyPreview, Some("Edit > Copy in the Preview window");
    C::ViewOutline => C::ViewOutline, IN_A_MENU;
    C::ViewFlat => C::ViewFlat, IN_A_MENU;
    C::ViewColumns => C::ViewColumns, IN_A_MENU;
    C::ViewIcons => C::ViewIcons, IN_A_MENU;
    C::ViewFlatList => C::ViewFlatList, IN_A_MENU;
    C::ToggleLargeListIcons => C::ToggleLargeListIcons, IN_A_MENU;
    C::ToggleFoldersFirst => C::ToggleFoldersFirst, IN_A_MENU;
    C::SortBy(_) => C::SortBy(None), IN_A_MENU;
    C::SortDescending(_) => C::SortDescending(true), IN_A_MENU;
    C::ToggleColumn(_) => C::ToggleColumn(Column::ALL[1]), IN_A_MENU;
    C::MoveColumn { .. } => C::MoveColumn {
        column: Column::Size,
        left: true,
    }, Some("the menu of a column heading");
    C::ToggleAutoSizeColumns => C::ToggleAutoSizeColumns, IN_A_MENU;
    C::ToggleStagedChanges => C::ToggleStagedChanges, IN_A_MENU;
    C::GoBack => C::GoBack, IN_A_MENU;
    C::GoForward => C::GoForward, IN_A_MENU;
    C::OpenSelectedFolder => C::OpenSelectedFolder, IN_A_MENU;
    C::GoToEnclosingFolder => C::GoToEnclosingFolder, IN_A_MENU;
    C::ToggleFavorites => C::ToggleFavorites, IN_A_MENU;
    C::ToggleInspector => C::ToggleInspector, IN_A_MENU;
    C::ToggleDesktopToolbar => C::ToggleDesktopToolbar, IN_A_MENU;
    C::SelectInspectorTab(_) => C::SelectInspectorTab(0), IN_A_MENU;
    C::FocusSearch => C::FocusSearch, IN_A_MENU;
    C::FocusFilesSearch => C::FocusFilesSearch, IN_A_MENU;
    C::FocusPreviousPane => C::FocusPreviousPane, IN_A_MENU;
    C::FocusNextPane => C::FocusNextPane, IN_A_MENU;
    C::ToggleSearch => C::ToggleSearch, Some("the toolbar's form of Edit > Search Archive");
    C::SearchQuery(_) => C::SearchQuery(String::new()), Some("text typed in a search field");
    C::FilesSearchQuery(_) => C::FilesSearchQuery(String::new()), Some("text typed in a search field");
    C::RefreshSelectedPlace => C::RefreshSelectedPlace, IN_A_MENU;
    C::SelectAll => C::SelectAll, IN_A_MENU;
    C::ClearSelection => C::ClearSelection, IN_A_MENU;
    C::SelectByFilter(_) => C::SelectByFilter(FilterStart::Last), IN_A_MENU;
    C::CancelOperation => C::CancelOperation, IN_A_MENU;
    C::Cut => C::Cut, IN_A_MENU;
    C::Copy => C::Copy, IN_A_MENU;
    C::Paste => C::Paste, IN_A_MENU;
    C::AddFiles(_) => C::AddFiles(UpdateMode::AddReplace), IN_A_MENU;
    C::AddFolder(_) => C::AddFolder(UpdateMode::AddReplace), IN_A_MENU;
    C::NewFolder => C::NewFolder, IN_A_MENU;
    C::Appearance(_) => C::Appearance(Appearance::System), IN_A_MENU;
    C::ToggleHiddenFiles => C::ToggleHiddenFiles, IN_A_MENU;
    C::Help(_) => C::Help(HelpItem::Documentation), IN_A_MENU;
    C::MoveArchive(_) => C::MoveArchive(MoveTarget::Rename), IN_A_MENU;
}

#[test]
fn every_command_has_a_menu_item_or_a_reason_for_none() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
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
    let rows: String = find_commands(&ArchiveWorkspace::default().desktop_menus())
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
