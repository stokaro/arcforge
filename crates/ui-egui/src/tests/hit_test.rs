//! What a screen reader finds at a point of the window, as it asks when it
//! follows the pointer or a finger (#738).

use accesskit_consumer::{NodeRef, Tree, common_filter};
use egui::accesskit::{Action, Point};

use super::*;

/// Every control that shows has to be found at its center. AccessKit searches
/// the last child first and does not clip, so a list that covers its neighbors
/// or a row that reaches out of its list would be found there.
fn covered_controls(output: egui::FullOutput) -> (usize, Vec<String>) {
    let tree = Tree::new(output.platform_output.accesskit_update.unwrap(), true);
    let root = tree.state().root();
    let describe = |node: &NodeRef<'_>| {
        let bounds = node.raw_bounds();
        format!("{:?} {:?} {bounds:?}", node.role(), node.label())
    };
    let mut controls = 0;
    let mut covered = Vec::new();
    let mut waiting: Vec<_> = root.children().collect();
    while let Some(node) = waiting.pop() {
        waiting.extend(node.children());
        let operable = node.data().supports_action(Action::Click)
            || node.data().supports_action(Action::Focus);
        if !operable || common_filter(&node) != accesskit_consumer::FilterResult::Include {
            continue;
        }
        let bounds = node.raw_bounds().expect("a control has bounds");
        // A row scrolled out of view keeps a line of one point at the edge, see
        // `accessible_bounds`. The center of a row that shows two points or
        // less there is on the line of the next row.
        if bounds.width() <= 2.0 || bounds.height() <= 2.0 {
            continue;
        }
        controls += 1;
        let center = Point::new(
            f64::midpoint(bounds.x0, bounds.x1),
            f64::midpoint(bounds.y0, bounds.y1),
        );
        let found = root.node_at_point(center, &common_filter);
        // A scroll bar is drawn over the rows at the edge of their list.
        if found.is_some_and(|found| found.role() == egui::accesskit::Role::ScrollBar) {
            continue;
        }
        let mut inside = found;
        while let Some(element) = inside
            && element.id() != node.id()
        {
            inside = element.parent();
        }
        if inside.is_none() {
            covered.push(format!(
                "{} is under {}",
                describe(&node),
                found.map_or_else(|| "nothing".into(), |found| describe(&found))
            ));
        }
    }
    (controls, covered)
}

/// The name of the element around the one named `name`, as the platform
/// adapters give it to readers. They leave out egui's plain containers.
pub(super) fn parent_for_readers(
    update: &egui::accesskit::TreeUpdate,
    name: &str,
) -> Option<String> {
    let tree = Tree::new(update.clone(), true);
    let mut waiting = vec![tree.state().root()];
    while let Some(node) = waiting.pop() {
        if node.label().as_deref() == Some(name) {
            return node.filtered_parent(&common_filter)?.label();
        }
        waiting.extend(node.children());
    }
    panic!("{name} is not in the tree")
}

struct Scene {
    context: egui::Context,
    workspace: ArchiveWorkspace,
    size: egui::Vec2,
    frame: u32,
    _fixture: Fixture,
}

impl Scene {
    /// Three panes, with more rows in both lists than they can show.
    fn new(size: egui::Vec2, native_toolbar: bool) -> Self {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        context.enable_accesskit();
        configure_style(&context);
        let names: Vec<_> = (0..60)
            .map(|index| format!("Folder {:02}/Entry {index:02}.txt", index / 3))
            .collect();
        let entries: Vec<_> = names
            .iter()
            .map(|name| (name.as_bytes(), &b"text"[..]))
            .collect();
        fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
        let mut workspace = opened_workspace(&fixture, &context);
        workspace.show_sidebar = true;
        workspace.show_inspector = true;
        workspace.set_native_toolbar_attached(native_toolbar);
        let home = fixture.path.parent().unwrap();
        workspace.favorites_rows = (0..40)
            .map(|index| {
                let kind = FavoritesRowKind::Directory {
                    expanded: false,
                    count: None,
                };
                let label = format!("Place {index:02}");
                files_row(&home.join(&label), &label, 0, kind)
            })
            .collect();
        let mut scene = Self {
            context,
            workspace,
            size,
            frame: 0,
            _fixture: fixture,
        };
        scene.draw(vec![]);
        scene.workspace.select_row(1, egui::Modifiers::NONE);
        finish_job(&mut scene.workspace);
        scene.draw(vec![]);
        scene
    }

    fn draw(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        self.frame += 1;
        native_workspace_frame(
            &self.context,
            &mut self.workspace,
            self.size,
            self.frame,
            events,
        )
    }

    fn scroll(&mut self, at: egui::Pos2, delta: egui::Vec2) {
        self.draw(vec![egui::Event::PointerMoved(at)]);
        self.draw(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Trackpad,
            modifiers: egui::Modifiers::NONE,
        }]);
        for _ in 0..10 {
            self.draw(vec![]);
        }
    }

    /// The controls of this frame that something else covers.
    fn faults(&mut self, scene: &str) -> Vec<String> {
        let output = self.draw(vec![]);
        let (controls, covered) = covered_controls(output);
        assert!(controls > 20, "{scene}: only {controls} controls");
        covered
            .into_iter()
            .map(|fault| format!("{scene}, {:?}: {fault}", self.size))
            .collect()
    }
}

/// A row that is wider than its list and one that is scrolled half out of it
/// end at the edges of the list. A row scrolled out keeps a line at the edge.
#[test]
fn bounds_end_where_a_scroll_area_hides_the_widget() {
    let context = egui::Context::default();
    context.enable_accesskit();
    context.add_plugin(super::super::accessible_bounds::VisibleBounds);
    let area = egui::Rect::from_min_max(egui::pos2(20.0, 30.0), egui::pos2(120.0, 90.0));
    let place = |left: f32, top: f32| {
        egui::Rect::from_min_size(egui::pos2(left, top), egui::vec2(200.0, 20.0))
    };
    let rows = [
        (
            "inside",
            egui::Rect::from_min_max(egui::pos2(20.0, 50.0), egui::pos2(90.0, 70.0)),
        ),
        ("half above", place(20.0, 20.0)),
        ("above", place(20.0, -40.0)),
        ("below", place(20.0, 140.0)),
        ("to the left", place(-300.0, 40.0)),
        ("to the right", place(500.0, 40.0)),
    ];
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        ui.set_clip_rect(area);
        for (name, rect) in rows {
            ui.interact(rect, egui::Id::unique(name), egui::Sense::click())
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        }
    });
    output.textures_delta.clear();
    let update = output.platform_output.accesskit_update.unwrap();
    let bounds = |name: &str| {
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(name))
            .unwrap_or_else(|| panic!("{name} is not in the tree"));
        let bounds = node.bounds().unwrap();
        [bounds.x0, bounds.y0, bounds.x1, bounds.y1]
    };
    assert_eq!(bounds("inside"), [20.0, 50.0, 90.0, 70.0]);
    assert_eq!(bounds("half above"), [20.0, 30.0, 120.0, 40.0]);
    assert_eq!(bounds("above"), [20.0, 30.0, 120.0, 31.0]);
    assert_eq!(bounds("below"), [20.0, 89.0, 120.0, 90.0]);
    assert_eq!(bounds("to the left"), [20.0, 40.0, 21.0, 60.0]);
    assert_eq!(bounds("to the right"), [119.0, 40.0, 120.0, 60.0]);
}

#[test]
fn every_visible_control_is_found_at_its_center() {
    let mut faults = Vec::new();
    for native_toolbar in [false, true] {
        for size in [egui::vec2(1100.0, 700.0), egui::vec2(820.0, 480.0)] {
            for mode in [
                ViewMode::Outline,
                ViewMode::List,
                ViewMode::FlatList,
                ViewMode::Columns,
                ViewMode::Icons,
            ] {
                let mut scene = Scene::new(size, native_toolbar);
                scene.workspace.set_view(mode, &scene.context);
                finish_job(&mut scene.workspace);
                scene.draw(vec![]);
                faults.extend(scene.faults(&format!("{mode:?}")));
                // Rows and the Inspector's values then lie across the edges.
                let middle = size.y / 2.0;
                for (x, delta) in [
                    (size.x * 0.45, egui::vec2(-60.0, -37.0)),
                    (size.x * 0.1, egui::vec2(0.0, -37.0)),
                    (size.x * 0.9, egui::vec2(0.0, -90.0)),
                ] {
                    scene.scroll(egui::pos2(x, middle), delta);
                }
                faults.extend(scene.faults(&format!("{mode:?}, scrolled")));
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}
