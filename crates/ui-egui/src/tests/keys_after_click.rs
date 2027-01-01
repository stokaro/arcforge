//! A slow frame can bring a click and the key after it together. The key
//! acts on what the click selected, as when they come in two frames.

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1300.0, 780.0);

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn stroke(key: egui::Key) -> [egui::Event; 2] {
    [true, false].map(|pressed| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    })
}

/// A click on notes.txt whose release comes in one frame with `key`, and two
/// idle frames after it. `selected` is the folder selected before the click.
fn click_notes_with(key: egui::Key, selected: Option<&str>) -> ArchiveWorkspace {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    if let Some(folder) = selected {
        workspace.select_row_key(
            &RowKey::Folder(folder.into()),
            egui::Modifiers::NONE,
            &context,
        );
    }
    let output = native_workspace_frame(&context, &mut workspace, SIZE, 0, vec![]);
    let (notes, _) = painted_text_rect(&output, "notes.txt").expect("the notes.txt row");
    let at = notes.center();
    let down = vec![egui::Event::PointerMoved(at), button(at, true)];
    native_workspace_frame(&context, &mut workspace, SIZE, 1, down);
    let [press, release] = stroke(key);
    let together = vec![button(at, false), press, release];
    native_workspace_frame(&context, &mut workspace, SIZE, 2, together);
    for frame in 3..5 {
        native_workspace_frame(&context, &mut workspace, SIZE, frame, vec![]);
    }
    finish_job(&mut workspace);
    workspace
}

fn rename_key() -> egui::Key {
    if cfg!(target_os = "macos") {
        egui::Key::Enter
    } else {
        egui::Key::F2
    }
}

#[test]
fn the_rename_key_after_a_click_edits_the_clicked_row() {
    for selected in [None, Some("Docs/")] {
        let workspace = click_notes_with(rename_key(), selected);
        let text = workspace.inline_rename.as_ref().map(|edit| &*edit.text);
        assert_eq!(text, Some("notes.txt"), "selected before: {selected:?}");
    }
}

#[test]
fn delete_after_a_click_removes_the_clicked_row() {
    let workspace = click_notes_with(egui::Key::Delete, Some("Docs/"));
    let document = workspace.document.as_ref().unwrap();
    let left: Vec<_> = (0..4).filter(|id| document.entry(*id).is_some()).collect();
    assert_eq!(left, [1, 2, 3], "only notes.txt is removed");
}
