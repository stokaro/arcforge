//! `docs/commands.md` lists the menu bar, and every command is in it (#146).

use std::path::Path;

use arcforge_platform_macos::menu_bar_items;
use objc2::MainThreadMarker;

use super::Test;

pub(crate) const TESTS: &[Test] = &[
    ("every_command_is_in_the_menu_bar", every_command),
    ("no_two_items_share_a_shortcut", shortcuts),
    ("commands_document_lists_the_menu_bar", document),
];

/// Move to Trash, Documents, Desktop and Downloads. The toolbar's Move menu
/// has them; File > Move To… reaches every folder.
const IN_THE_MOVE_MENU: [isize; 4] = [51, 52, 53, 54];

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
