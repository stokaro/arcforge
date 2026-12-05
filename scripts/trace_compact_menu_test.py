"""Instrument the isolated Linux test checkout after the native replay."""

from pathlib import Path
import sys


def replace_once(path, original, changed):
    source = path.read_text()
    assert source.count(original) == 1, (path, original)
    path.write_text(source.replace(original, changed, 1))


def main():
    ui = Path(sys.argv[1]) / "crates/ui-egui/src"
    menu = ui / "desktop_menu.rs"
    replace_once(menu,
        "        egui::ScrollArea::vertical()\n            .id_salt(scroll_id)",
        "        let output = egui::ScrollArea::vertical()\n            .id_salt(scroll_id)")
    replace_once(menu,
        """            .show(ui, |ui| self.desktop_menu_rows(ui, entries, menu_height))
            .inner""",
        """            .show(ui, |ui| self.desktop_menu_rows(ui, entries, menu_height));
        if matches!(entries.first(), Some(MenuEntry::Item { title, .. }) if title == "New archive…") {
            eprintln!("opening={opening} match={} offset={:?} rate={:?} delta={:?} focus={:?} inner={:?}",
                output.id == ui.make_persistent_id(egui::IdSalt::new(scroll_id)), output.state.unclamped_offset(),
                output.state.velocity(), ui.input(|input| input.smooth_scroll_delta()),
                ui.memory(|memory| memory.focused()), output.inner_rect);
        }
        output.inner""")
    replace_once(ui / "tests.rs",
        """    let reopened = render(&mut workspace, vec![]);
    assert!(visible(&reopened, "New archive…").is_some());""",
        """    let reopened = render(&mut workspace, vec![]);
    eprintln!("reopened={} row={:?}", egui::Popup::is_any_open(&context),
        painted_text_rect(&reopened, "New archive…"));
    for pass in 0..5 {
        let frame = render(&mut workspace, vec![]);
        eprintln!("reopen pass={pass} row={:?}", painted_text_rect(&frame, "New archive…"));
    }
    assert!(visible(&reopened, "New archive…").is_some());""")


if __name__ == "__main__":
    main()
