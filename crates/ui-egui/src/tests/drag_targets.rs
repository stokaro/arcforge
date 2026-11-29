//! Drop targets while dragging rows: a collapsed folder that opens, file rows
//! and the empty space below the rows, and scrolling at the list's edge.

use super::*;

/// Real frames with pointer events, at a tenth of a second each.
struct Frames<'a> {
    context: &'a egui::Context,
    size: egui::Vec2,
    index: u32,
}

impl<'a> Frames<'a> {
    fn new(context: &'a egui::Context, size: egui::Vec2) -> Self {
        configure_style(context);
        Self {
            context,
            size,
            index: 0,
        }
    }

    fn send(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let output = native_workspace_frame(self.context, workspace, self.size, self.index, events);
        self.index += 1;
        output
    }

    fn row(&mut self, workspace: &mut ArchiveWorkspace, name: &str) -> egui::Pos2 {
        let output = self.send(workspace, vec![]);
        painted_text_rect(&output, name)
            .unwrap_or_else(|| panic!("{name} is not drawn"))
            .0
            .center()
    }

    /// Press on `from` and move to `to` in steps, so egui sees a drag.
    fn drag(&mut self, workspace: &mut ArchiveWorkspace, from: egui::Pos2, to: egui::Pos2) {
        self.send(
            workspace,
            vec![
                egui::Event::PointerMoved(from),
                egui::Event::PointerButton {
                    pos: from,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        for step in 1..=4 {
            self.send(
                workspace,
                vec![egui::Event::PointerMoved(from.lerp(to, step as f32 / 4.0))],
            );
        }
        assert!(
            egui::DragAndDrop::has_payload_of_type::<moving::MovePayload>(self.context),
            "the drag did not start"
        );
    }

    fn release(&mut self, workspace: &mut ArchiveWorkspace, at: egui::Pos2) {
        self.send(
            workspace,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        self.send(workspace, vec![]);
        finish_job(workspace);
    }
}

/// The destination outline: a 2-point stroke in the selection color.
fn drop_outline(output: &egui::FullOutput) -> Option<egui::Rect> {
    fn find(shape: &egui::epaint::Shape) -> Option<egui::Rect> {
        match shape {
            egui::epaint::Shape::Rect(rect)
                if rect.stroke.width == 2.0 && rect.stroke.color == selection_color() =>
            {
                Some(rect.rect)
            }
            egui::epaint::Shape::Vec(shapes) => shapes.iter().find_map(find),
            _ => None,
        }
    }
    output.shapes.iter().find_map(|shape| find(&shape.shape))
}

#[test]
fn a_collapsed_folder_opens_while_a_drag_rests_on_it_and_its_file_rows_take_the_drop() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    let source = frames.row(&mut workspace, "notes.txt");
    let docs = frames.row(&mut workspace, "Docs");
    frames.drag(&mut workspace, source, docs);
    assert!(!workspace.expanded_folders.contains("Docs/"));
    // Rest on the folder for less than the delay: it stays closed, and only
    // its row is outlined.
    let mut output = None;
    for _ in 0..4 {
        output = Some(frames.send(&mut workspace, vec![egui::Event::PointerMoved(docs)]));
    }
    let outline = drop_outline(&output.unwrap()).expect("the folder row is outlined");
    assert!(
        outline.contains(docs) && outline.height() < 30.0,
        "{outline:?}"
    );
    assert!(!workspace.expanded_folders.contains("Docs/"));
    assert_eq!(
        workspace
            .spring
            .as_ref()
            .map(|spring| spring.folder.as_str()),
        Some("Docs/")
    );
    for _ in 0..6 {
        frames.send(&mut workspace, vec![egui::Event::PointerMoved(docs)]);
    }
    finish_job(&mut workspace);
    assert!(workspace.expanded_folders.contains("Docs/"));
    assert!(egui::DragAndDrop::has_payload_of_type::<moving::MovePayload>(&context));

    // guide.txt is a file inside Docs: dropping on it moves into Docs.
    let output = frames.send(&mut workspace, vec![egui::Event::PointerMoved(docs)]);
    let guide = painted_text_rect(&output, "guide.txt")
        .expect("the opened folder shows its file")
        .0
        .center();
    let images = painted_text_rect(&output, "Images")
        .expect("the opened folder shows its subfolder")
        .0
        .center();
    // On a file row of the opened folder, the folder and all its visible
    // rows are outlined as one group.
    let output = frames.send(&mut workspace, vec![egui::Event::PointerMoved(guide)]);
    let outline = drop_outline(&output).expect("the destination group is outlined");
    assert!(
        outline.contains(docs) && outline.contains(guide) && outline.contains(images),
        "{outline:?}"
    );
    frames.release(&mut workspace, guide);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(entry_name(&workspace, 0), "Docs/notes.txt");
}

#[test]
fn leaving_a_collapsed_folder_before_the_delay_keeps_it_closed() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    let source = frames.row(&mut workspace, "notes.txt");
    let docs = frames.row(&mut workspace, "Docs");
    let archive = frames.row(&mut workspace, "Archive");
    frames.drag(&mut workspace, source, docs);
    for _ in 0..4 {
        frames.send(&mut workspace, vec![egui::Event::PointerMoved(docs)]);
    }
    for _ in 0..4 {
        frames.send(&mut workspace, vec![egui::Event::PointerMoved(archive)]);
    }
    finish_job(&mut workspace);
    assert!(!workspace.expanded_folders.contains("Docs/"));
    assert!(!workspace.expanded_folders.contains("Archive/"));
    frames.release(&mut workspace, archive);
    assert_eq!(entry_name(&workspace, 0), "Archive/notes.txt");
    assert!(workspace.spring.is_none());
}

#[test]
fn the_empty_space_below_the_rows_takes_a_drop_into_the_open_folder() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.toggle_folder("Docs/".into(), &context);
    finish_job(&mut workspace);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    let guide = frames.row(&mut workspace, "guide.txt");
    let below = egui::pos2(guide.x, 650.0);
    frames.drag(&mut workspace, guide, below);
    // The open folder is the root: the whole list is outlined.
    let output = frames.send(&mut workspace, vec![egui::Event::PointerMoved(below)]);
    let outline = drop_outline(&output).expect("the list is outlined");
    assert!(
        outline.contains(guide) && outline.contains(below),
        "{outline:?}"
    );
    frames.release(&mut workspace, below);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(entry_name(&workspace, 1), "guide.txt");
    assert!(workspace.toolbar_state().can_undo);
}

#[test]
fn a_folder_that_already_holds_every_dragged_item_is_not_a_target() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    let source = frames.row(&mut workspace, "notes.txt");
    let below = egui::pos2(source.x, 650.0);
    frames.drag(&mut workspace, source, below);
    // notes.txt is at the root, so the empty space and its own row are not
    // destinations, and nothing is outlined.
    let output = frames.send(&mut workspace, vec![egui::Event::PointerMoved(below)]);
    assert_eq!(drop_outline(&output), None);
    let output = frames.send(&mut workspace, vec![egui::Event::PointerMoved(source)]);
    assert_eq!(drop_outline(&output), None);
    frames.send(&mut workspace, vec![egui::Event::PointerMoved(below)]);
    frames.release(&mut workspace, below);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(entry_name(&workspace, 0), "notes.txt");
    assert!(!workspace.toolbar_state().can_undo, "nothing was staged");
}

#[test]
fn a_drag_held_at_the_bottom_edge_scrolls_the_list() {
    let fixture = Fixture::new(b"unused.txt");
    let names: Vec<String> = (0..80)
        .map(|index| format!("file-{index:02}.txt"))
        .collect();
    let entries: Vec<(&[u8], &[u8])> = names
        .iter()
        .map(|name| (name.as_bytes(), b"x".as_slice()))
        .chain([(b"Target/inside.txt".as_slice(), b"y".as_slice())])
        .collect();
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 600.0));
    let output = frames.send(&mut workspace, vec![]);
    assert_eq!(workspace.visible_rows.start, 0);
    let drawn: Vec<egui::Rect> = names
        .iter()
        .filter_map(|name| painted_text_rect(&output, name).map(|(rect, _)| rect))
        .collect();
    let first = drawn.first().expect("rows are drawn").center();
    let bottom = drawn
        .iter()
        .map(|rect| rect.center().y)
        .fold(f32::MIN, f32::max);
    assert!(
        drawn.len() < names.len(),
        "the list must be taller than the window"
    );
    let edge = egui::pos2(first.x, bottom);
    frames.drag(&mut workspace, first, edge);
    for _ in 0..6 {
        frames.send(&mut workspace, vec![egui::Event::PointerMoved(edge)]);
    }
    assert!(
        workspace.visible_rows.start > 0,
        "the list did not scroll: {:?}",
        workspace.visible_rows
    );
    // Moving away from the edge stops the scrolling. The visible range
    // follows the scroll offset one frame later.
    let middle = egui::pos2(first.x, 300.0);
    for _ in 0..2 {
        frames.send(&mut workspace, vec![egui::Event::PointerMoved(middle)]);
    }
    let settled = workspace.visible_rows.clone();
    for _ in 0..3 {
        frames.send(&mut workspace, vec![egui::Event::PointerMoved(middle)]);
    }
    assert_eq!(workspace.visible_rows, settled);
}
