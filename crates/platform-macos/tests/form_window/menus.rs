//! `docs/commands.md` lists the menu bar, and every command is in it (#146).

use std::path::Path;

use arcforge_platform_macos::{
    Command, Edition, HelpItem, PresetTitles, State, menu_bar_items, menu_bar_items_after,
    menu_heights, move_menu_items, overflow_button_found, overflow_items, preset_menu_items,
    preset_menu_items_after, toolbar_items,
};
use objc2::MainThreadMarker;

use super::Test;

pub(crate) const TESTS: &[Test] = &[
    (
        "the_default_toolbar_follows_the_archive_actions",
        default_toolbar,
    ),
    ("text_toolbar_keeps_both_mode_actions", text_toolbar),
    (
        "sort_keys_include_columns_hidden_in_the_document",
        sort_keys,
    ),
    (
        "archive_search_preserves_typing_ahead_of_the_next_frame",
        archive_search,
    ),
    (
        "share_requires_a_saved_archive_and_keeps_inspector_state",
        share,
    ),
    (
        "files_search_fits_beside_refresh_without_losing_the_query",
        files_search,
    ),
    (
        "the_file_menu_explains_unavailable_archive_folders",
        restricted_folders,
    ),
    (
        "the_window_menu_keeps_documents_with_different_names",
        document_menu,
    ),
    ("every_command_is_in_the_menu_bar", every_command),
    ("no_two_items_share_a_shortcut", shortcuts),
    ("each_menu_fits_a_laptop_screen", heights),
    ("command_line_tool", command_line_tool),
    ("spotlight_importer", spotlight_importer),
    ("commands_document_lists_the_menu_bar", document),
    ("the_move_menu_lists_the_folders_the_user_added", places),
    ("the_preset_menus_list_the_saved_presets", presets),
    ("the_overflow_menu_enables_what_the_toolbar_does", overflow),
    (
        "the_overflow_button_is_told_from_the_menus_of_items",
        overflow_button,
    ),
    (
        "a_left_out_command_is_in_no_menu_and_on_no_button",
        left_out_commands,
    ),
    ("the_menus_follow_a_change_of_the_edition", changed_commands),
    (
        "the_toolbar_keeps_the_buttons_the_edition_has",
        left_out_buttons,
    ),
    (
        "the_menus_name_arcforge_unpacker_free_and_point_to_arcforge",
        unpacker,
    ),
];

/// The Move menu's shortcuts and the toolbar Share picker. File > Move To…
/// reaches each destination. Settings has the Places page.
const TOOLBAR_ONLY: [isize; 6] = [51, 52, 53, 54, 97, 126];

fn install_default_items(toolbar: &objc2_app_kit::NSToolbar) {
    use objc2_app_kit::NSToolbarDelegate;

    // Test the set from the delegate, regardless of earlier customizations.
    // Never persist the test's reordering in the process's defaults domain.
    toolbar.setAutosavesConfiguration(false);
    let defaults = toolbar
        .delegate()
        .unwrap()
        .toolbarDefaultItemIdentifiers(toolbar);
    for index in (0..toolbar.items().count()).rev() {
        toolbar.removeItemAtIndex(index as isize);
    }
    for (index, id) in defaults.into_iter().enumerate() {
        toolbar.insertItemWithItemIdentifier_atIndex(&id, index as isize);
    }
}

fn default_toolbar(mtm: MainThreadMarker) {
    use super::pictures;
    use arcforge_platform_macos::NativeShell;
    use objc2_app_kit::{NSAppearanceNameAqua, NSApplication, NSToolbarItemGroup};
    use raw_window_handle::WindowHandle;

    // SAFETY: AppKit's appearance name is immutable on the main thread.
    let window = pictures::owner(mtm, unsafe { NSAppearanceNameAqua });
    // SAFETY: The owner retains this view until the shell is dropped.
    let handle = unsafe { WindowHandle::borrow_raw(pictures::handle(&window)) };
    let shell = NativeShell::attach_document(&handle, Edition::default(), false, || {}).unwrap();
    let toolbar = window.toolbar().unwrap();
    install_default_items(&toolbar);
    let hidden = State {
        inspector_visible: false,
        ..State::default()
    };
    shell.update(&hidden, [0., 0.]);
    let items = window.toolbar().unwrap().items();
    let names = items
        .iter()
        .filter_map(|item| {
            item.itemIdentifier()
                .to_string()
                .strip_prefix("org.stokaro.arcforge.")
                .map(str::to_owned)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        ["archive", "edit", "mode", "share", "search", "inspector"]
    );
    let find = |suffix: &str| {
        items
            .iter()
            .find(|item| item.itemIdentifier().to_string().ends_with(suffix))
            .unwrap()
    };
    let modes = find(".mode").downcast::<NSToolbarItemGroup>().unwrap();
    let share = find(".share");
    let inspector = find(".inspector").downcast::<NSToolbarItemGroup>().unwrap();
    assert_eq!(inspector.subitems().count(), 1);
    assert_eq!(modes.subitems().count(), 2);
    assert!(!share.isEnabled());
    assert!(!inspector.isSelectedAtIndex(0));
    shell.update(
        &State {
            inspector_visible: true,
            can_share_archive: true,
            direct_mode: true,
            ..State::default()
        },
        [0., 0.],
    );
    assert!(inspector.isSelectedAtIndex(0));
    assert!(!modes.isSelectedAtIndex(0));
    assert!(modes.isSelectedAtIndex(1));
    assert!(share.isEnabled());
    let _ = shell.drain_commands();
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: Each toolbar item retains its installed selector and the
    // shell owns both targets. Neither command opens a window here.
    unsafe {
        assert!(app.sendAction_to_from(
            share.action().unwrap(),
            share.target().as_deref(),
            Some(&share)
        ));
        assert_eq!(shell.drain_commands(), [Command::ShareArchive]);
        assert!(inspector.isSelectedAtIndex(0));
        inspector.setSelected_atIndex(false, 0);
        assert!(app.sendAction_to_from(
            inspector.action().unwrap(),
            inspector.target().as_deref(),
            Some(&inspector)
        ));
        assert_eq!(shell.drain_commands(), [Command::ToggleInspector]);
    }
    shell.update(&hidden, [0., 0.]);
    assert!(!inspector.isSelectedAtIndex(0));
    assert!(!modes.isSelectedAtIndex(1));
    assert!(!share.isEnabled());

    let layout = || {
        toolbar
            .items()
            .iter()
            .map(|item| item.itemIdentifier().to_string())
            .collect::<Vec<_>>()
    };
    let original = layout();
    let without_modes =
        |cmd: &Command| !matches!(cmd, Command::ToggleCollectMode | Command::ToggleDirectMode);
    shell.update_offers(&without_modes);
    assert!(!layout().iter().any(|id| id.ends_with(".mode")));
    shell.update_offers(&|_| true);
    assert_eq!(layout(), original, "The edition hid Modes temporarily");
    let index = original
        .iter()
        .position(|id| id.ends_with(".mode"))
        .unwrap();
    toolbar.removeItemAtIndex(index as isize);
    let customized = layout();
    shell.update_offers(&without_modes);
    shell.update_offers(&|_| true);
    assert_eq!(layout(), customized, "The user removed Modes");
    shell.update_offers(&|cmd| *cmd != Command::ShareArchive);
    shell.update(
        &State {
            can_share_archive: true,
            ..State::default()
        },
        [0., 0.],
    );
    assert!(!layout().iter().any(|id| id.ends_with(".share")));
    shell.update_offers(&|_| true);
    assert_eq!(layout(), customized);
}

fn text_toolbar(mtm: MainThreadMarker) {
    use super::pictures;
    use arcforge_platform_macos::NativeShell;
    use objc2_app_kit::{
        NSAccessibility, NSAppearanceNameAqua, NSApplication, NSCell, NSToolbarDisplayMode,
        NSToolbarItemGroup, NSToolbarItemGroupSelectionMode, NSView,
    };
    use raw_window_handle::WindowHandle;

    // SAFETY: AppKit's appearance name is immutable on the main thread.
    let window = pictures::owner(mtm, unsafe { NSAppearanceNameAqua });
    // SAFETY: The owner retains this view until the shell is dropped.
    let handle = unsafe { WindowHandle::borrow_raw(pictures::handle(&window)) };
    let shell = NativeShell::attach_document(&handle, Edition::default(), false, || {}).unwrap();
    let toolbar = window.toolbar().unwrap();
    install_default_items(&toolbar);
    let original_mode = toolbar.displayMode();
    window.setContentSize(objc2_foundation::NSSize::new(1450., 700.));
    fn save_available(node: &(impl NSAccessibility + objc2::Message), depth: u8) -> Option<bool> {
        if node
            .accessibilityLabel()
            .is_some_and(|label| label.to_string() == "Save")
        {
            return Some(node.isAccessibilityEnabled());
        }
        let next = depth.checked_sub(1)?;
        node.accessibilityChildren()?.into_iter().find_map(|child| {
            if let Some(view) = child.downcast_ref::<NSView>() {
                save_available(view, next)
            } else {
                save_available(child.downcast_ref::<NSCell>()?, next)
            }
        })
    }
    let save_state = || {
        window
            .accessibilityChildren()?
            .into_iter()
            .filter_map(|view| view.downcast::<NSView>().ok())
            .find(|view| {
                view.accessibilityRole()
                    .is_some_and(|role| role.to_string() == "AXToolbar")
            })
            .and_then(|view| save_available(&*view, 6))
    };
    let mode_group = || {
        toolbar
            .items()
            .iter()
            .find(|item| item.itemIdentifier().to_string().ends_with(".mode"))
            .unwrap()
            .downcast::<NSToolbarItemGroup>()
            .unwrap()
    };
    let mut state = State {
        can_toggle_collect: true,
        can_toggle_direct_mode: true,
        direct_mode: true,
        ..State::default()
    };
    toolbar.setDisplayMode(NSToolbarDisplayMode::LabelOnly);
    shell.update(&state, [0., 0.]);
    window.contentView().unwrap().layoutSubtreeIfNeeded();
    assert_eq!(save_state(), Some(false));
    state.can_save = true;
    shell.update(&state, [0., 0.]);
    assert_eq!(save_state(), Some(true));
    state.can_save = false;
    shell.update(&state, [0., 0.]);
    assert_eq!(save_state(), Some(false));
    let group = mode_group();
    let items = group.subitems();
    assert_eq!(items.count(), 2);
    assert_eq!(items.objectAtIndex(0).label().to_string(), "Collect");
    assert_eq!(items.objectAtIndex(1).label().to_string(), "✓ Direct Mode");
    let app = NSApplication::sharedApplication(mtm);
    let _ = shell.drain_commands();
    for (item, expected) in items
        .into_iter()
        .zip([Command::ToggleCollectMode, Command::ToggleDirectMode])
    {
        assert!(item.isEnabled());
        let action = item.action().unwrap();
        assert_eq!(action, objc2::sel!(runToolbarCommand:));
        // SAFETY: The live shell owns the target and its checked selector.
        assert!(unsafe { app.sendAction_to_from(action, item.target().as_deref(), Some(&item)) });
        assert_eq!(shell.drain_commands(), [expected]);
    }
    state.direct_mode = false;
    state.collecting = true;
    state.can_toggle_direct_mode = false;
    shell.update(&state, [0., 0.]);
    assert_eq!(
        group.subitems().objectAtIndex(0).label().to_string(),
        "✓ Collect"
    );
    assert_eq!(
        group.subitems().objectAtIndex(1).label().to_string(),
        "Direct Mode"
    );
    assert!(!group.subitems().objectAtIndex(1).isEnabled());
    toolbar.setDisplayMode(NSToolbarDisplayMode::IconAndLabel);
    shell.update(&state, [0., 0.]);
    let restored = mode_group();
    assert_eq!(
        restored.selectionMode(),
        NSToolbarItemGroupSelectionMode::SelectAny
    );
    assert!(restored.isSelectedAtIndex(0));
    assert!(!restored.isSelectedAtIndex(1));
    assert!(!restored.subitems().objectAtIndex(1).isEnabled());
    // Reinstall the default set in the palette, then return to the
    // previous style before the next update in the document.
    for (temporary, final_mode) in [
        (
            NSToolbarDisplayMode::LabelOnly,
            NSToolbarDisplayMode::IconOnly,
        ),
        (
            NSToolbarDisplayMode::IconOnly,
            NSToolbarDisplayMode::LabelOnly,
        ),
    ] {
        toolbar.setDisplayMode(temporary);
        install_default_items(&toolbar);
        toolbar.setDisplayMode(final_mode);
        shell.update(&state, [0., 0.]);
        assert_eq!(
            mode_group().selectionMode() == NSToolbarItemGroupSelectionMode::SelectAny,
            final_mode == NSToolbarDisplayMode::IconOnly
        );
    }
    shell.update_offers(&|command| *command != Command::ToggleDirectMode);
    shell.update(&state, [0., 0.]);
    assert_eq!(mode_group().label().to_string(), "✓ Collect");
    state.collecting = false;
    shell.update(&state, [0., 0.]);
    assert_eq!(mode_group().label().to_string(), "Collect");
    // AppKit shares display mode across live windows with this identifier,
    // even when configuration autosave is off.
    toolbar.setDisplayMode(original_mode);
}

fn share(mtm: MainThreadMarker) {
    use super::pictures;
    use arcforge_platform_macos::NativeShell;
    use objc2_app_kit::{NSAppearanceNameAqua, NSApplication, NSToolbarItemGroup};
    use raw_window_handle::WindowHandle;

    // SAFETY: AppKit's appearance name is immutable on the main thread.
    let window = pictures::owner(mtm, unsafe { NSAppearanceNameAqua });
    // SAFETY: The owner retains this view until the shell is dropped.
    let handle = unsafe { WindowHandle::borrow_raw(pictures::handle(&window)) };
    let shell = NativeShell::attach_document(&handle, Edition::default(), false, || {}).unwrap();
    // Recreate a saved v7 layout that uses the combined item.
    let toolbar = window.toolbar().unwrap();
    toolbar.setAutosavesConfiguration(false);
    toolbar.setDisplayMode(objc2_app_kit::NSToolbarDisplayMode::IconOnly);
    install_default_items(&toolbar);
    for (index, item) in toolbar.items().to_vec().into_iter().enumerate().rev() {
        let id = item.itemIdentifier().to_string();
        if id.ends_with(".share") || id.ends_with(".inspector") {
            toolbar.removeItemAtIndex(index as isize);
        }
    }
    toolbar.insertItemWithItemIdentifier_atIndex(
        &objc2_foundation::NSString::from_str("org.stokaro.arcforge.inspector-share"),
        4,
    );
    shell.update(&State::default(), [0., 0.]);
    let group = window
        .toolbar()
        .unwrap()
        .items()
        .iter()
        .find(|item| {
            item.itemIdentifier()
                .to_string()
                .ends_with(".inspector-share")
        })
        .unwrap()
        .downcast::<NSToolbarItemGroup>()
        .unwrap();
    let button = group.subitems().objectAtIndex(1);
    assert!(!button.isEnabled());
    assert_ne!(button.tag(), 0, "Share is still a placeholder");
    let update = |dirty| {
        shell.update(
            &State {
                can_share_archive: true,
                inspector_visible: true,
                dirty,
                ..State::default()
            },
            [0., 0.],
        )
    };
    update(true);
    assert!(!button.isEnabled());
    assert!(
        button
            .toolTip()
            .unwrap()
            .to_string()
            .contains("Save changes")
    );
    update(false);
    assert!(button.isEnabled());
    assert!(group.isSelectedAtIndex(0));
    let app = NSApplication::sharedApplication(mtm);
    let action = group.action().unwrap();
    assert_eq!(action, objc2::sel!(toggleGroupedInspector:));
    let _ = shell.drain_commands();
    group.setSelected_atIndex(true, 1);
    // SAFETY: The installed group owns the checked selector. The shell
    // keeps its target alive. This only enqueues a request, never a service.
    assert!(unsafe { app.sendAction_to_from(action, group.target().as_deref(), Some(&group)) });
    assert_eq!(shell.drain_commands(), [Command::ShareArchive]);
    assert!(group.isSelectedAtIndex(0));
    assert!(!group.isSelectedAtIndex(1));
    group.setSelected_atIndex(false, 0);
    // SAFETY: Same retained target and selector as above.
    assert!(unsafe { app.sendAction_to_from(action, group.target().as_deref(), Some(&group)) });
    assert_eq!(shell.drain_commands(), [Command::ToggleInspector]);
}

fn archive_search(mtm: MainThreadMarker) {
    use super::pictures;
    use arcforge_platform_macos::NativeShell;
    use objc2_app_kit::{NSAppearanceNameAqua, NSSearchToolbarItem};
    use objc2_foundation::NSString;
    use raw_window_handle::WindowHandle;

    // SAFETY: AppKit's appearance name is immutable on the main thread.
    let window = pictures::owner(mtm, unsafe { NSAppearanceNameAqua });
    // SAFETY: The owner retains this view until the shell is dropped.
    let handle = unsafe { WindowHandle::borrow_raw(pictures::handle(&window)) };
    let shell = NativeShell::attach_document(&handle, Edition::default(), false, || {}).unwrap();
    window.setContentSize(objc2_foundation::NSSize::new(1450., 700.));
    let toolbar = window.toolbar().unwrap();
    install_default_items(&toolbar);
    let field = toolbar
        .items()
        .into_iter()
        .find_map(|item| item.downcast::<NSSearchToolbarItem>().ok())
        .unwrap()
        .searchField();
    let mut state = State {
        can_search: true,
        search_query: ".".into(),
        ..State::default()
    };
    shell.update(&state, [0., 0.]);
    assert_eq!(field.stringValue().to_string(), ".");
    // The test window is never ordered on screen. Host the actual field
    // in the document if AppKit left it in the collapsed toolbar.
    if field.window().is_none() {
        window.contentView().unwrap().addSubview(&field);
    }
    assert!(window.makeFirstResponder(Some(&field)));
    let editor = field.currentEditor().expect("active toolbar search");
    // The edit has happened but AppKit has yet to send its action.
    field.setStringValue(&NSString::from_str(".p"));
    shell.update(&state, [0., 0.]);
    assert_eq!(field.stringValue().to_string(), ".p");
    state.search_query = ".p".into();
    field.setStringValue(&NSString::from_str(".png"));
    shell.update(&state, [0., 0.]);
    assert!(std::ptr::eq(&*editor, &*field.currentEditor().unwrap()));
    assert_eq!(field.stringValue().to_string(), ".png");
    // Applying a filter must clear even the editor. Otherwise losing
    // focus can send the previous text back to the archive.
    state.search_query.clear();
    shell.update(&state, [0., 0.]);
    assert_eq!(field.stringValue().to_string(), ".png");
    super::drive::send(&field);
    assert_eq!(
        shell.drain_commands(),
        [Command::SearchQuery(".png".into())]
    );
    // Queue the archive edit on both sides of an unrelated Files query.
    // SAFETY: The retained window owns its frame view and Files controls.
    let frame = unsafe { window.contentView().unwrap().superview().unwrap() };
    let files = frame
        .subviews()
        .iter()
        .find_map(|view| view.downcast::<objc2_app_kit::NSSearchField>().ok())
        .expect("Files search");
    super::drive::send(&field);
    super::drive::search(&files, "notes");
    super::drive::send(&field);
    shell.clear_archive_search();
    assert_eq!(field.stringValue().to_string(), "");
    assert_eq!(
        shell.drain_commands(),
        [Command::FilesSearchQuery("notes".into())]
    );
    assert!(window.makeFirstResponder(None));
    for command in shell.drain_commands() {
        if let arcforge_platform_macos::Command::SearchQuery(query) = command {
            assert!(query.is_empty());
        }
    }
    assert_eq!(field.stringValue().to_string(), "");
}

fn files_search(mtm: MainThreadMarker) {
    use super::pictures;
    use arcforge_platform_macos::NativeShell;
    use objc2_app_kit::{NSAccessibility, NSAppearanceNameAqua, NSSearchField};
    use objc2_foundation::NSString;
    use raw_window_handle::WindowHandle;

    // SAFETY: AppKit's appearance name is immutable on the main thread.
    let window = pictures::owner(mtm, unsafe { NSAppearanceNameAqua });
    // SAFETY: The owner retains this view until the shell is dropped.
    let handle = unsafe { WindowHandle::borrow_raw(pictures::handle(&window)) };
    let shell = NativeShell::attach_document(&handle, Edition::default(), false, || {}).unwrap();
    // SAFETY: The retained window owns its frame view and the Files controls.
    let frame = unsafe { window.contentView().unwrap().superview().unwrap() };
    let field = frame
        .subviews()
        .iter()
        .find_map(|view| view.downcast::<NSSearchField>().ok())
        .expect("Files search");
    let resize = |width| shell.update_files_controls(Some(([10., 80., width, 24.], "", true)));
    resize(142.);
    assert_eq!(field.frame().size.width, 107.);
    assert_eq!(field.placeholderString().unwrap().to_string(), "Search");
    assert!(window.makeFirstResponder(Some(&field)));
    field.setStringValue(&NSString::from_str("guide"));
    let editor = field.currentEditor().unwrap();
    for (width, hint) in [(89., ""), (220., "Search Files"), (142., "Search")] {
        resize(width);
        assert_eq!(
            field
                .placeholderString()
                .map(|s| s.to_string())
                .unwrap_or_default(),
            hint
        );
        assert_eq!(
            field.accessibilityLabel().unwrap().to_string(),
            "Search Files"
        );
        assert_eq!(field.stringValue().to_string(), "guide");
        assert!(std::ptr::eq(&*editor, &*field.currentEditor().unwrap()));
    }
}

fn document_menu(mtm: MainThreadMarker) {
    use super::pictures;
    use arcforge_platform_macos::NativeShell;
    use objc2_app_kit::{NSAppearanceNameAqua, NSApplication, NSWindow};
    use objc2_foundation::NSString;
    use raw_window_handle::WindowHandle;
    let app = NSApplication::sharedApplication(mtm);
    let document = |name: &str| {
        // SAFETY: AppKit's appearance name is immutable on the main thread.
        let window = pictures::owner(mtm, unsafe { NSAppearanceNameAqua });
        // The viewport may already have the document title before
        // the native shell installs this window's menu bar.
        window.setTitle(&NSString::from_str(name));
        // SAFETY: The owner retains this view until the shell is dropped.
        let handle = unsafe { WindowHandle::borrow_raw(pictures::handle(&window)) };
        let shell =
            NativeShell::attach_document(&handle, Edition::default(), false, || {}).unwrap();
        shell.show_menus();
        shell.update(
            &State {
                title: name.into(),
                ..State::default()
            },
            [0.0, 0.0],
        );
        (window, shell)
    };
    let occurrences = |window: &NSWindow| {
        app.windowsMenu()
            .unwrap()
            .itemArray()
            .iter()
            .filter(|item| item.title() == window.title())
            .count()
    };
    let (first, destination) = document("Field notes.zip");
    assert_eq!(occurrences(&first), 1);
    let (second, source) = document("Delivery.zip");
    for shell in [&source, &destination, &source] {
        shell.show_menus();
        assert_eq!(
            occurrences(&first),
            1,
            "The destination disappeared or occurs twice"
        );
        assert_eq!(
            occurrences(&second),
            1,
            "The source disappeared or occurs twice"
        );
    }
    assert!(!first.isVisible() && !second.isVisible());
    drop(source);
    destination.show_menus();
    assert_eq!(occurrences(&second), 0);
    assert_eq!(occurrences(&first), 1);
    drop(destination);
}

fn sort_keys(mtm: MainThreadMarker) {
    use super::pictures;
    use arcforge_platform_macos::{ARCHIVE_COLUMNS, NativeShell};
    use objc2_app_kit::{NSAppearanceNameAqua, NSApplication};
    use objc2_foundation::NSString;
    use raw_window_handle::WindowHandle;

    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: AppKit's appearance name is immutable on the main thread.
    let window = pictures::owner(mtm, unsafe { NSAppearanceNameAqua });
    // SAFETY: The owner retains this view until the shell is dropped.
    let handle = unsafe { WindowHandle::borrow_raw(pictures::handle(&window)) };
    let shell = NativeShell::attach_document(&handle, Edition::default(), false, || {}).unwrap();
    shell.show_menus();
    let mut menu = app.mainMenu().unwrap();
    for title in ["View", "Sort By"] {
        menu = menu
            .itemWithTitle(&NSString::from_str(title))
            .unwrap()
            .submenu()
            .unwrap();
    }
    let item = |name| menu.itemWithTitle(&NSString::from_str(name)).unwrap();
    let crc = ARCHIVE_COLUMNS
        .iter()
        .position(|&title| title == "CRC-32")
        .unwrap() as u8;
    for sort in [None, Some((crc, false)), Some((crc, true)), None] {
        shell.update(
            &State {
                can_change_folder_order: true,
                column_mask: 1, // Only Name is shown in the document.
                sort,
                ..State::default()
            },
            [0.0, 0.0],
        );
        for (index, name) in ARCHIVE_COLUMNS.iter().enumerate() {
            let key = item(name);
            assert!(!key.isHidden() && key.isEnabled(), "{name}");
            assert_eq!(
                key.state() != 0,
                sort.is_some_and(|(key, _)| usize::from(key) == index)
            );
        }
        assert_eq!(item("Archive Order").state() != 0, sort.is_none());
        for (label, descending) in [("Ascending", false), ("Descending", true)] {
            assert_eq!(item(label).isEnabled(), sort.is_some());
            assert_eq!(
                item(label).state() != 0,
                sort.is_some_and(|(_, down)| down == descending)
            );
        }
    }
}

fn restricted_folders(mtm: MainThreadMarker) {
    use super::pictures;
    use arcforge_platform_macos::NativeShell;
    use objc2_app_kit::{NSAppearanceNameAqua, NSApplication};
    use objc2_foundation::NSString;
    use raw_window_handle::WindowHandle;

    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: AppKit's appearance name is immutable on the main thread.
    let window = pictures::owner(mtm, unsafe { NSAppearanceNameAqua });
    // SAFETY: The owner retains this view until the shell is dropped.
    let handle = unsafe { WindowHandle::borrow_raw(pictures::handle(&window)) };
    let shell = NativeShell::attach_document(&handle, Edition::default(), false, || {}).unwrap();
    shell.show_menus();
    let file = app
        .mainMenu()
        .unwrap()
        .itemWithTitle(&NSString::from_str("File"))
        .unwrap()
        .submenu()
        .unwrap();
    let item = |name| file.itemWithTitle(&NSString::from_str(name)).unwrap();
    let open = item("Open as Folder in Finder");
    let folders = item("Archive Folders");
    let explanation = "This edition can browse and extract archives here.";
    for reason in [None, Some(explanation), None] {
        shell.update(
            &State {
                no_folders: reason,
                can_open_as_folder: reason.is_none(),
                ..State::default()
            },
            [0.0, 0.0],
        );
        assert!(!open.isHidden());
        assert_eq!(open.isEnabled(), reason.is_none());
        assert_eq!(
            open.toolTip().map(|message| message.to_string()).as_deref(),
            reason
        );
        assert_eq!(folders.isHidden(), reason.is_some());
        assert!(!item("Quick Look").isHidden());
        shell.update_offers(&in_the_free_edition);
        assert_eq!(folders.isHidden(), reason.is_some());
        shell.update_offers(&|_| true);
        assert_eq!(folders.isHidden(), reason.is_some());
    }
    assert!(!window.isVisible());
}

fn every_command(_: MainThreadMarker) {
    let (_, without) = menu_bar_items(Edition::default()).unwrap();
    assert_eq!(without, TOOLBAR_ONLY, "tags of commands without an item");
}

/// A 13-inch MacBook Air shows 900 points in its default size before 2022
/// and 956 since, and the menu bar takes up to 37 of them (#966).
fn heights(_: MainThreadMarker) {
    let heights = menu_heights().unwrap();
    let titles: Vec<&str> = heights.iter().map(|(title, _)| title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "ArcForge", "File", "Edit", "View", "Go", "Archive", "Window", "Help"
        ]
    );
    for (title, height) in heights {
        assert!((20.0..=850.0).contains(&height), "{title}: {height} points");
        println!("{title}: {height} points");
    }
}

fn command_line_tool(_: MainThreadMarker) {
    let (items, _) = menu_bar_items(Edition::default()).unwrap();
    let commands = items
        .iter()
        .filter(|[menu, title, _]| menu == "ArcForge" && title.contains("Command-Line Tool"))
        .map(|[_, title, _]| title.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        commands,
        ["Install Command-Line Tool…", "Remove Command-Line Tool…"]
    );
    let (store, _) = menu_bar_items(Edition {
        command_line_tool: false,
        ..Edition::default()
    })
    .unwrap();
    assert!(
        store
            .iter()
            .all(|[_, title, _]| !title.contains("Command-Line Tool"))
    );
}

/// The direct-download editions offer the Spotlight importer in the
/// application menu; the sandboxed ones do not (#104).
fn spotlight_importer(_: MainThreadMarker) {
    let titles = |edition| {
        let (items, _) = menu_bar_items(edition).unwrap();
        items
            .into_iter()
            .filter(|[menu, title, _]| menu == "ArcForge" && title.contains("Spotlight"))
            .map(|[_, title, _]| title)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        titles(Edition::default()),
        ["Install Spotlight Importer…", "Remove Spotlight Importer…"]
    );
    assert!(
        titles(Edition {
            command_line_tool: false,
            spotlight_importer: false,
            ..Edition::default()
        })
        .is_empty()
    );
}

fn shortcuts(_: MainThreadMarker) {
    let (items, _) = menu_bar_items(Edition::default()).unwrap();
    for (index, item) in items.iter().enumerate() {
        let same = items[..index]
            .iter()
            .find(|other| !item[2].is_empty() && other[2] == item[2]);
        assert_eq!(same, None, "the key of {item:?} is taken");
    }
}

/// An edition without presets, new names and updates from the disk. Presets are one by
/// one in `State`, which has none then.
fn in_the_free_edition(command: &Command) -> bool {
    !matches!(
        command,
        Command::EditPresets
            | Command::SelectByFilter
            | Command::RenameSelected
            | Command::UpdateFiles
            | Command::UpdateFolder
            | Command::FreshenFiles
            | Command::FreshenFolder
            | Command::SynchronizeFolder
    )
}

fn left_out_commands(_: MainThreadMarker) {
    let edition = Edition {
        name: Some("Free"),
        offers: &in_the_free_edition,
        ..Edition::default()
    };
    let (full, _) = menu_bar_items(Edition::default()).unwrap();
    let (free, _) = menu_bar_items(edition).unwrap();
    let gone: Vec<(&str, &str)> = full
        .iter()
        .filter(|item| !free.contains(item))
        .map(|[menu, title, _]| (menu.as_str(), title.as_str()))
        .collect();
    assert_eq!(
        gone,
        [
            ("File › New Archive with Preset", "Edit Presets…"),
            ("Edit", "Rename…"),
            ("Edit", "Select by Filter…"),
            ("Archive › Extract with Preset", "Edit Presets…"),
            ("Archive › Update from Disk", "Update Files…"),
            ("Archive › Update from Disk", "Update Folder…"),
            ("Archive › Update from Disk", "Freshen Files…"),
            ("Archive › Update from Disk", "Freshen Folder…"),
            ("Archive › Update from Disk", "Synchronize Folder…"),
        ]
    );
    // The archive's own file keeps its commands.
    for title in ["Rename…", "Move To…"] {
        assert!(
            free.iter()
                .any(|item| item[0] == "File" && item[1] == title)
        );
    }
    let toolbar = toolbar_items(edition).unwrap();
    let extract: Vec<&str> = toolbar
        .iter()
        .flat_map(|(_, titles)| titles)
        .filter_map(|title| title.strip_prefix("› "))
        .filter(|title| title.contains("Preset"))
        .collect();
    assert!(extract.is_empty(), "{extract:?}");
}

/// The level of the user can change while the app runs (#1161), up and down.
fn changed_commands(_: MainThreadMarker) {
    let all = |_: &Command| true;
    let free = Edition {
        offers: &in_the_free_edition,
        ..Edition::default()
    };
    let (up, without) = menu_bar_items_after(free, &all).unwrap();
    assert_eq!(up, menu_bar_items(Edition::default()).unwrap().0);
    assert_eq!(without, TOOLBAR_ONLY);
    let (down, _) = menu_bar_items_after(Edition::default(), &in_the_free_edition).unwrap();
    assert_eq!(down, menu_bar_items(free).unwrap().0);
}

/// ArcForge Unpacker names itself in the application and Help menus
/// and points to ArcForge from Help (#643).
fn unpacker(_: MainThreadMarker) {
    let edition = Edition {
        application: "ArcForge Unpacker",
        command_line_tool: false,
        spotlight_importer: false,
        ..Edition::default()
    };
    let (items, _) = menu_bar_items(edition).unwrap();
    let titles: Vec<(&str, &str)> = items
        .iter()
        .filter(|[menu, ..]| !["File", "Edit", "View", "Go", "Archive"].contains(&menu.as_str()))
        .map(|[menu, title, _]| (menu.as_str(), title.as_str()))
        .collect();
    for item in [
        ("ArcForge Unpacker", "About ArcForge Unpacker"),
        ("ArcForge Unpacker", "Hide ArcForge Unpacker"),
        ("ArcForge Unpacker", "Quit ArcForge Unpacker"),
        ("Help", "ArcForge Unpacker Help"),
        ("Help", "Privacy Policy"),
        ("Help", "Create Archives with ArcForge"),
    ] {
        assert!(titles.contains(&item), "{item:?} in {titles:?}");
    }
    // The File menu has the way to ArcForge in the place of New Archive.
    let without_new_archive = Edition {
        offers: &|command| *command != Command::NewArchive,
        ..edition
    };
    for (edition, shown) in [(edition, false), (without_new_archive, true)] {
        let (items, _) = menu_bar_items(edition).unwrap();
        let leads = |menu: &str| {
            items
                .iter()
                .any(|item| item[0] == menu && item[1] == "Create Archives with ArcForge")
        };
        assert_eq!((leads("File"), leads("Help")), (shown, true));
    }
    assert!(
        !titles.iter().any(|(menu, _)| *menu == "ArcForge"),
        "{titles:?}"
    );
}

/// A group loses the button of a left-out command, and a group without one
/// is in neither the customization sheet nor a saved layout.
fn left_out_buttons(_: MainThreadMarker) {
    let buttons = |offers: &dyn Fn(&Command) -> bool| -> Vec<Vec<String>> {
        toolbar_items(Edition {
            offers,
            ..Edition::default()
        })
        .unwrap()
        .into_iter()
        .map(|(_, titles)| {
            titles
                .into_iter()
                .filter(|title| !title.starts_with('›'))
                .collect()
        })
        .collect()
    };
    let has = |found: &[Vec<String>], group: &[&str]| found.iter().any(|titles| titles == group);
    let full = buttons(&|_| true);
    assert!(has(&full, &["Extract", "Save", "Test", "Move"]), "{full:?}");
    assert!(
        has(&full, &["Add", "View", "Delete", "New Folder"]),
        "{full:?}"
    );
    // AppKit uses the group label for the only remaining button.
    let free = toolbar_items(Edition {
        offers: &|command| {
            !matches!(
                command,
                Command::Save | Command::AddFiles | Command::DeleteSelected | Command::NewFolder
            )
        },
        ..Edition::default()
    })
    .unwrap();
    assert!(
        free.iter()
            .any(|(label, items)| label == "View" && items == &["View"]),
        "{free:?}"
    );
    let reading = buttons(&|command| {
        !matches!(
            command,
            Command::Save
                | Command::AddFiles
                | Command::PreviewSelected
                | Command::DeleteSelected
                | Command::NewFolder
        )
    });
    assert!(has(&reading, &["Extract", "Test", "Move"]), "{reading:?}");
    assert_eq!(reading.len() + 1, full.len(), "{reading:?}");
}

fn places(_: MainThreadMarker) {
    let state = |places: &[(&str, bool)]| State {
        can_move_archive: true,
        move_places: places
            .iter()
            .map(|(title, there)| ((*title).to_owned(), *there))
            .collect(),
        ..State::default()
    };
    let items = move_menu_items(
        &state(&[("Old", true)]),
        &state(&[("Work", true), ("Server", false)]),
    )
    .unwrap();
    let items: Vec<(&str, bool)> = items
        .iter()
        .map(|(title, enabled)| (title.as_str(), *enabled))
        .collect();
    assert_eq!(
        items[1..],
        [
            ("Documents", true),
            ("Desktop", true),
            ("Downloads", true),
            ("Work", true),
            ("Server", false),
            ("Other Folder…", true),
            ("Edit Places…", true),
        ]
    );
}

/// A menu without presets has no separator, and the lists do not grow when
/// the presets change (#48, #797).
fn presets(_: MainThreadMarker) {
    let state = |create: (&[&str], bool), extract: (&[&str], bool)| {
        let titles = |(titles, has_default): (&[&str], bool)| PresetTitles {
            titles: titles.iter().map(|title| (*title).to_owned()).collect(),
            has_default,
        };
        State {
            create_presets: titles(create),
            extract_presets: titles(extract),
            ..State::default()
        }
    };
    let item = |title: &str, command| (title.to_owned(), command);
    let edit = item("Edit Presets…", Some(Command::EditPresets));
    let separator = item("", None);
    let none = state((&[], false), (&[], false));
    let some = state((&["Photos"], false), (&["Notes", "Scans"], true));

    let only_edit = vec![edit.clone()];
    assert_eq!(
        preset_menu_items(Edition::default(), std::slice::from_ref(&none)).unwrap(),
        [only_edit.clone(), only_edit.clone(), only_edit.clone()]
    );

    let create = vec![
        item("Photos", Some(Command::NewArchiveWith(Some(0)))),
        separator.clone(),
        edit.clone(),
    ];
    let extract = vec![
        item("Notes", Some(Command::ExtractWith(Some(0)))),
        item("Scans", Some(Command::ExtractWith(Some(1)))),
        item("No Preset", Some(Command::ExtractWith(None))),
        separator,
        edit,
    ];
    let more = state((&["Old", "Older"], true), (&["Old"], false));
    let listed = [create, extract.clone(), extract];
    assert_eq!(
        preset_menu_items(Edition::default(), &[more, some.clone()]).unwrap(),
        listed
    );
    assert_eq!(
        preset_menu_items(Edition::default(), &[some.clone(), none]).unwrap(),
        [only_edit.clone(), only_edit.clone(), only_edit]
    );

    // An edition without presets lists none, whatever the state says.
    let edition = Edition {
        offers: &in_the_free_edition,
        ..Edition::default()
    };
    let one = std::slice::from_ref(&some);
    let lists_none = |menus: Vec<Vec<(String, Option<Command>)>>| {
        let preset = |command: &Option<Command>| {
            matches!(
                command,
                Some(Command::NewArchiveWith(_) | Command::ExtractWith(_) | Command::EditPresets)
            )
        };
        for menu in menus {
            assert!(!menu.iter().any(|(_, command)| preset(command)), "{menu:?}");
        }
    };
    lists_none(preset_menu_items(edition, one).unwrap());
    // They come and go with the level of the user (#1161).
    let all = |_: &Command| true;
    assert_eq!(preset_menu_items_after(edition, one, &all).unwrap(), listed);
    lists_none(preset_menu_items_after(Edition::default(), one, &in_the_free_edition).unwrap());
}

fn overflow(_: MainThreadMarker) {
    let state = State {
        can_test: true,
        ..State::default()
    };
    let items = overflow_items(&state).unwrap();
    assert_eq!(items.len(), 10, "{items:?}");
    for name in ["Collect", "Direct Mode", "Share", "Inspector"] {
        assert!(items.iter().any(|(title, _, _)| title == name), "{items:?}");
    }
    for (title, button, item) in &items {
        assert_eq!(item, button, "{title} in the overflow menu");
    }
    assert!(items.contains(&("Test".into(), true, true)), "{items:?}");
    assert!(items.contains(&("Save".into(), false, false)), "{items:?}");
}

/// Extract and Move are pop-up buttons too, also in the wide toolbar, and must
/// not be taken for the overflow button (#781).
fn overflow_button(_: MainThreadMarker) {
    let widths = [(1600.0, false), (700.0, true), (1600.0, false)];
    let found = overflow_button_found(&widths).unwrap();
    assert_eq!(found, widths.map(|(_, found)| found));
}

fn document(_: MainThreadMarker) {
    // The full edition's menu bar, which has no pointer to ArcForge.
    let edition = Edition {
        offers: &|command| {
            !matches!(
                command,
                Command::Help(HelpItem::CreatingArchives | HelpItem::PrivacyPolicy)
            )
        },
        ..Edition::default()
    };
    let (items, _) = menu_bar_items(edition).unwrap();
    let rows: String = items
        .iter()
        .map(|[menu, title, key]| format!("| {menu} | {title} | {key} |\n"))
        .collect();
    let table = format!("\n| Menu | Command | Shortcut |\n| --- | --- | --- |\n{rows}\n");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/commands.md");
    let document = std::fs::read_to_string(&path).unwrap();
    let start = "<!-- commands: macos -->\n";
    let from = document.find(start).expect("the macOS section") + start.len();
    let to = from + document[from..].find("<!-- end -->").expect("its end");
    if std::env::var_os("ARCFORGE_UPDATE_COMMAND_DOCS").is_some() {
        let updated = format!("{}{table}{}", &document[..from], &document[to..]);
        std::fs::write(&path, updated).unwrap();
    } else {
        assert_eq!(
            &document[from..to],
            table,
            "docs/commands.md is out of date; run this test with ARCFORGE_UPDATE_COMMAND_DOCS=1"
        );
    }
}
