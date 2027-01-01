//! Drop targets while dragging rows: a collapsed folder that opens, file rows
//! and the empty space below the rows, and scrolling at the list's edge.

use super::*;

/// Real frames with pointer events, at a tenth of a second each.
pub(super) struct Frames<'a> {
    context: &'a egui::Context,
    size: egui::Vec2,
    index: u32,
    /// Keys held in every frame, such as the copy modifier.
    pub(super) modifiers: egui::Modifiers,
}

impl<'a> Frames<'a> {
    pub(super) fn new(context: &'a egui::Context, size: egui::Vec2) -> Self {
        configure_style(context);
        Self {
            context,
            size,
            index: 0,
            modifiers: egui::Modifiers::NONE,
        }
    }

    pub(super) fn send(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let output = native_workspace_frame_with(
            self.context,
            workspace,
            self.size,
            self.index,
            events,
            self.modifiers,
        );
        self.index += 1;
        output
    }

    pub(super) fn row(&mut self, workspace: &mut ArchiveWorkspace, name: &str) -> egui::Pos2 {
        self.cell(workspace, name).0.center()
    }

    /// The painted text of `name` and its cell.
    fn cell(&mut self, workspace: &mut ArchiveWorkspace, name: &str) -> (egui::Rect, egui::Rect) {
        let output = self.send(workspace, vec![]);
        painted_row_rect(&output, name).unwrap_or_else(|| panic!("{name} is not drawn"))
    }

    /// Rest the pointer at `at` for `frames` frames.
    fn rest(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        at: egui::Pos2,
        frames: usize,
    ) -> egui::FullOutput {
        let mut output = None;
        for _ in 0..frames {
            output = Some(self.send(workspace, vec![egui::Event::PointerMoved(at)]));
        }
        output.expect("at least one frame")
    }

    /// Press on `from` and move to `to` in steps, so egui sees a drag.
    pub(super) fn drag(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        from: egui::Pos2,
        to: egui::Pos2,
    ) {
        self.send(
            workspace,
            vec![
                egui::Event::PointerMoved(from),
                egui::Event::PointerButton {
                    pos: from,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: self.modifiers,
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

    pub(super) fn release(&mut self, workspace: &mut ArchiveWorkspace, at: egui::Pos2) {
        self.release_only(workspace, at);
        self.send(workspace, vec![]);
        finish_job(workspace);
    }

    pub(super) fn release_only(&mut self, workspace: &mut ArchiveWorkspace, at: egui::Pos2) {
        self.send(
            workspace,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: self.modifiers,
            }],
        );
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
    let drawn: Vec<(egui::Rect, egui::Rect)> = names
        .iter()
        .filter_map(|name| painted_text_rect(&output, name))
        .collect();
    let first = drawn.first().expect("rows are drawn").0.center();
    let bottom = list_bottom(&drawn);
    assert!(
        drawn.len() < names.len(),
        "the list must be taller than the window"
    );
    let edge = egui::pos2(first.x, bottom - 4.0);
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

/// The bottom of the list: the lowest cell, which the list clips.
fn list_bottom(cells: &[(egui::Rect, egui::Rect)]) -> f32 {
    cells
        .iter()
        .map(|(_, cell)| cell.bottom())
        .fold(f32::MIN, f32::max)
}

/// A list of 80 files, taller than a 600-point window.
fn long_list_workspace(
    fixture: &Fixture,
    context: &egui::Context,
) -> (ArchiveWorkspace, Vec<String>) {
    let names: Vec<String> = (0..80)
        .map(|index| format!("file-{index:02}.txt"))
        .collect();
    let entries: Vec<(&[u8], &[u8])> = names
        .iter()
        .map(|name| (name.as_bytes(), b"x".as_slice()))
        .collect();
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    (opened_workspace(fixture, context), names)
}

#[test]
fn a_drop_just_below_the_last_row_goes_to_the_open_folder() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"Alpha/a.txt", b"a"), (b"Beta/b.txt", b"b")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.toggle_folder("Alpha/".into(), &context);
    finish_job(&mut workspace);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    let a = frames.row(&mut workspace, "a.txt");
    let (_, beta) = frames.cell(&mut workspace, "Beta");
    // Within egui's interaction radius of the last row, but not on it.
    let below = egui::pos2(beta.center().x, beta.bottom() + 3.0);
    frames.drag(&mut workspace, a, below);
    let output = frames.rest(&mut workspace, below, 9);
    let outline = drop_outline(&output).expect("the open folder is outlined");
    assert!(
        outline.contains(below) && outline.height() > 100.0,
        "{outline:?}"
    );
    assert!(
        !workspace.expanded_folders.contains("Beta/"),
        "the row above the pointer must not spring open"
    );
    frames.release(&mut workspace, below);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(entry_name(&workspace, 0), "a.txt");
}

#[test]
fn a_drop_while_the_list_updates_is_applied_when_it_is_ready() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    let source = frames.row(&mut workspace, "notes.txt");
    let docs = frames.row(&mut workspace, "Docs");
    frames.drag(&mut workspace, source, docs);
    for _ in 0..12 {
        frames.send(&mut workspace, vec![egui::Event::PointerMoved(docs)]);
        if workspace.expanded_folders.contains("Docs/") {
            break;
        }
    }
    assert!(workspace.expanded_folders.contains("Docs/"));
    // The opened folder's rows are still being listed, as with a slow list
    // on a large archive, when the pointer is released.
    let worker = workspace.worker.take();
    frames.send(&mut workspace, vec![egui::Event::PointerMoved(docs)]);
    assert!(!workspace.toolbar_state().can_move);
    frames.release_only(&mut workspace, docs);
    assert!(!egui::DragAndDrop::has_payload_of_type::<moving::MovePayload>(&context));
    workspace.worker = worker;
    finish_job(&mut workspace);
    frames.send(&mut workspace, vec![]);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(entry_name(&workspace, 0), "Docs/notes.txt");
    assert!(workspace.toolbar_state().can_undo);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_escape_cancels_the_drag_and_a_drop_waiting_for_folder_rows() {
    for (released, copy) in [(false, false), (true, false), (true, true), (false, true)] {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = moving_workspace(&fixture, &context);
        let original = fs::read(&fixture.path).unwrap();
        let mut frames = Frames::new(&context, egui::vec2(1092.0, 666.0));
        let source = frames.row(&mut workspace, "notes.txt");
        let target = frames.row(&mut workspace, "Docs");
        frames.drag(&mut workspace, source, target);
        while !workspace.expanded_folders.contains("Docs/") {
            assert!(frames.index < 25, "Docs did not spring open");
            frames.send(&mut workspace, vec![egui::Event::PointerMoved(target)]);
        }
        // Hold the real listing reply. Keep the queue available so we can
        // also detect an edit submitted in the same frame as Escape.
        let (held, requests, _replies) = Worker::test_channels();
        let worker = workspace.worker.replace(held);
        if copy {
            frames.modifiers = egui::Modifiers::ALT;
        }
        if released {
            frames.release_only(&mut workspace, target);
            assert_eq!(
                workspace.pending_drop.as_ref().map(|drop| drop.2),
                Some(copy)
            );
        }
        frames.send(
            &mut workspace,
            archive_key(egui::Key::Escape, frames.modifiers),
        );
        if !released {
            frames.release_only(&mut workspace, target);
        }
        assert!(
            workspace.pending_drop.is_none(),
            "Escape after release = {released}, copy = {copy}"
        );
        assert!(!workspace.edit_pending, "Escape after release = {released}");
        assert!(
            requests.try_recv().is_err(),
            "unexpected request, released = {released}"
        );
        workspace.worker = worker;
        finish_job(&mut workspace);
        frames.send(&mut workspace, vec![]);
        finish_job(&mut workspace);
        assert_eq!(entry_name(&workspace, 0), "notes.txt");
        assert!(!workspace.has_staged_edits() && !workspace.toolbar_state().can_undo);
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn mac_a_conflicting_drag_preserves_both_source_rows_and_the_existing_undo_step() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let original = stored_zip_entries(&[
        (b"Alpine lake.png", b"alpine"),
        (b"Blue hour.png", b"blue"),
        (b"Photos/Blue hour.png", b"existing"),
        (b"Notes.txt", b"notes"),
        (b"Docs/guide.txt", b"guide"),
    ]);
    fs::write(&fixture.path, &original).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.move_items(vec![RowKey::Entry(3)], "Docs".into(), &context);
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 3), "Docs/Notes.txt");
    let alerts = temporary_copies::script_alerts(&mut workspace, &[NativeAlertAnswer::Cancel]);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::COMMAND, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.selected_entries, BTreeSet::from([0, 1]));
    let mut frames = Frames::new(&context, egui::vec2(1092.0, 666.0));
    let source = frames.row(&mut workspace, "Alpine lake.png");
    let target = frames.row(&mut workspace, "Photos");
    frames.drag(&mut workspace, source, target);
    frames.release(&mut workspace, target);
    assert!(workspace.native_alert_pending(), "{:?}", workspace.error);
    workspace.service_native_picker(&NoNativeParent, &context);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(!workspace.native_alert_pending());
    {
        let alerts = alerts.lock().unwrap();
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].dismiss, Dismiss::Ok);
        assert!(alerts[0].actions.is_empty());
        assert!(alerts[0].question.contains("Photos"));
        assert!(alerts[0].detail.contains("Photos/Blue hour.png"));
        assert!(alerts[0].detail.contains("Nothing was moved"));
    }
    assert_eq!(workspace.selected_entries, BTreeSet::from([0, 1]));
    assert_eq!(entry_name(&workspace, 0), "Alpine lake.png");
    assert_eq!(entry_name(&workspace, 1), "Blue hour.png");
    assert_eq!(entry_name(&workspace, 2), "Photos/Blue hour.png");
    assert!(workspace.toolbar_state().can_undo);
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 3), "Notes.txt");
    assert!(!workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[cfg(target_os = "macos")]
#[test]
fn dismissing_a_move_conflict_keeps_a_newer_background_extraction_failure() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"Notes.txt", b"mine"), (b"Docs/Notes.txt", b"other")]),
    )
    .unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    let answer = std::rc::Rc::new(std::cell::RefCell::new(None));
    let reply = answer.clone();
    workspace.set_native_alerts(Box::new(move |_, _| {
        crate::answer_from_callback(|callback| {
            *reply.borrow_mut() = Some(callback);
            Ok(())
        })
    }));
    workspace.move_items(vec![RowKey::Entry(0)], "Docs".into(), &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.native_alert_pending());
    workspace.finish_background_extraction(
        None,
        false,
        &Err(ArchiveError::Unsupported("test failure".into())),
    );
    assert!(
        workspace
            .error
            .as_deref()
            .is_some_and(|error| error.contains("test failure"))
    );
    let error = workspace.error.clone();
    let status = workspace.status.clone();
    answer.borrow_mut().take().unwrap()(NativeAlertAnswer::Cancel);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(!workspace.native_alert_pending());
    assert_eq!(workspace.error, error);
    assert_eq!(workspace.status, status);
}

#[test]
fn the_first_visible_row_takes_a_drop_while_the_list_can_scroll_up() {
    let fixture = Fixture::new(b"unused.txt");
    let names: Vec<String> = (0..60)
        .map(|index| format!("Dir-{index:02}/f.txt"))
        .collect();
    let entries: Vec<(&[u8], &[u8])> = names
        .iter()
        .map(|name| (name.as_bytes(), b"x".as_slice()))
        .chain([(b"zz.txt".as_slice(), b"z".as_slice())])
        .collect();
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 600.0));
    let (_, cell) = frames.cell(&mut workspace, "Dir-05");
    frames.send(
        &mut workspace,
        vec![
            egui::Event::PointerMoved(cell.center()),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -5000.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let output = frames.rest(&mut workspace, cell.center(), 20);
    assert!(workspace.visible_rows.start > 0);
    let zz = painted_text_rect(&output, "zz.txt")
        .expect("zz.txt is drawn")
        .0
        .center();
    let (target, top) = (0..60)
        .map(|index| format!("Dir-{index:02}"))
        .filter_map(|name| {
            painted_text_rect(&output, &name)
                .filter(|(_, cell)| cell.height() >= METRICS.list_row - 0.5)
                .map(|(text, _)| (name, text.center()))
        })
        .min_by(|a, b| a.1.y.total_cmp(&b.1.y))
        .expect("a folder row is fully visible");
    frames.drag(&mut workspace, zz, top);
    let start = workspace.visible_rows.start;
    frames.rest(&mut workspace, top, 3);
    assert_eq!(
        workspace.visible_rows.start, start,
        "the list scrolled under the pointer"
    );
    frames.release(&mut workspace, top);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let moved = (0..61)
        .map(|id| entry_name(&workspace, id))
        .find(|name| name.ends_with("zz.txt"))
        .unwrap();
    assert_eq!(moved, format!("{target}/zz.txt"));
}

#[test]
fn a_drag_that_starts_at_the_edge_scrolls_only_toward_it() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, names) = long_list_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 600.0));
    let output = frames.send(&mut workspace, vec![]);
    let cells: Vec<_> = names
        .iter()
        .filter_map(|name| painted_text_rect(&output, name))
        .collect();
    let bottom = list_bottom(&cells);
    // Pressed on the last row inside the band, then moved up but not out
    // of it.
    let from = egui::pos2(cells[0].0.center().x, bottom - 1.0);
    let up = from - egui::vec2(0.0, 8.0);
    frames.drag(&mut workspace, from, up);
    frames.rest(&mut workspace, up, 6);
    assert_eq!(
        workspace.visible_rows.start, 0,
        "moving away from the edge scrolled"
    );
    assert_eq!(list_repaints(&context), 0, "the list is still scrolling");
    // Moving on toward the edge scrolls.
    frames.rest(&mut workspace, egui::pos2(from.x, bottom + 3.0), 6);
    assert!(workspace.visible_rows.start > 0);
}

/// Repaints that the list's own code asked for in the last frame. egui
/// repaints during a drag by itself, so the delay alone shows nothing.
fn list_repaints(context: &egui::Context) -> usize {
    context
        .repaint_causes()
        .iter()
        .filter(|cause| {
            cause
                .file
                .replace('\\', "/")
                .ends_with("ui-egui/src/lib.rs")
        })
        .count()
}

#[test]
fn resting_at_an_edge_the_list_cannot_scroll_past_does_not_repaint_continuously() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, names) = long_list_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 600.0));
    let source = frames.row(&mut workspace, &names[5]);
    let (_, first) = frames.cell(&mut workspace, &names[0]);
    let top = egui::pos2(first.center().x, first.top() + 3.0);
    frames.drag(&mut workspace, source, top);
    frames.rest(&mut workspace, top, 3);
    assert_eq!(workspace.visible_rows.start, 0);
    assert_eq!(list_repaints(&context), 0);
    // At the bottom edge there is more to show, so the list keeps scrolling.
    // A selected filename can also be painted in the path bar below the rows.
    let viewport = workspace.marquee_lanes[0].viewport;
    frames.rest(
        &mut workspace,
        egui::pos2(top.x, viewport.bottom() - 2.0),
        6,
    );
    assert!(list_repaints(&context) > 0);
    assert!(workspace.visible_rows.start > 0);
}

#[test]
fn a_folder_and_an_item_inside_it_dragged_to_their_parent_are_not_a_target() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.toggle_folder("Docs/".into(), &context);
    finish_job(&mut workspace);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    let guide = frames.row(&mut workspace, "guide.txt");
    let notes = frames.row(&mut workspace, "notes.txt");
    let document = workspace.document.clone().unwrap();
    let index = |name: &str| {
        workspace
            .rows
            .iter()
            .position(|row| row_full_path(&document, *row).trim_end_matches('/') == name)
            .unwrap_or_else(|| panic!("{name} row"))
    };
    let (docs, guide_index) = (index("Docs"), index("Docs/guide.txt"));
    workspace.select_row(docs, egui::Modifiers::NONE);
    workspace.select_row(guide_index, egui::Modifiers::COMMAND);
    assert_eq!(workspace.selection_count(), 2);
    frames.drag(&mut workspace, guide, notes);
    let output = frames.rest(&mut workspace, notes, 1);
    assert_eq!(drop_outline(&output), None);
    frames.release(&mut workspace, notes);
    assert!(!workspace.toolbar_state().can_undo, "nothing was staged");
}
