//! `docs/commands.md` lists the menu bar, and every command is in it (#146).

use std::path::Path;

use arcforge_platform_macos::{
    Command, PresetTitles, State, menu_bar_items, move_menu_items, overflow_button_found,
    overflow_items, preset_menu_items,
};
use objc2::MainThreadMarker;

use super::Test;

pub(crate) const TESTS: &[Test] = &[
    ("every_command_is_in_the_menu_bar", every_command),
    ("no_two_items_share_a_shortcut", shortcuts),
    ("commands_document_lists_the_menu_bar", document),
    ("the_move_menu_lists_the_folders_the_user_added", places),
    ("the_preset_menus_list_the_saved_presets", presets),
    ("the_overflow_menu_enables_what_the_toolbar_does", overflow),
    (
        "the_overflow_button_is_told_from_the_menus_of_items",
        overflow_button,
    ),
];

/// Move to Trash, Documents, Desktop, Downloads and Edit Places…. The
/// toolbar's Move menu has them; File > Move To… reaches every folder, and
/// Settings has the Places page.
const IN_THE_MOVE_MENU: [isize; 5] = [51, 52, 53, 54, 97];

fn every_command(_: MainThreadMarker) {
    let (_, without) = menu_bar_items().unwrap();
    assert_eq!(
        without, IN_THE_MOVE_MENU,
        "tags of commands without an item"
    );
}

fn shortcuts(_: MainThreadMarker) {
    let (items, _) = menu_bar_items().unwrap();
    for (index, item) in items.iter().enumerate() {
        let same = items[..index]
            .iter()
            .find(|other| !item[2].is_empty() && other[2] == item[2]);
        assert_eq!(same, None, "the key of {item:?} is taken");
    }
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
        preset_menu_items(std::slice::from_ref(&none)).unwrap(),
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
    assert_eq!(
        preset_menu_items(&[more, some.clone()]).unwrap(),
        [create, extract.clone(), extract]
    );
    assert_eq!(
        preset_menu_items(&[some, none]).unwrap(),
        [only_edit.clone(), only_edit.clone(), only_edit]
    );
}

fn overflow(_: MainThreadMarker) {
    let state = State {
        can_test: true,
        ..State::default()
    };
    let items = overflow_items(&state).unwrap();
    assert_eq!(items.len(), 8, "{items:?}");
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
    let (items, _) = menu_bar_items().unwrap();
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
