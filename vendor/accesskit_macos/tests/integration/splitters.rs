// ArcForge addition: a splitter names what is on each side of it.

use std::ffi::c_void;

use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Orientation, Rect, Role, TreeId,
    TreeInfo, TreeUpdate,
};
use accesskit_macos::SubclassingAdapter;
use objc2::msg_send_id;
use objc2::rc::Id;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSView;
use objc2_foundation::{NSArray, NSString};

use crate::harness::{Test, tests};
use crate::util::new_view;

pub const TESTS: &[Test] = tests![
    a_splitter_names_the_panes_beside_it,
    a_splitter_at_the_edge_has_nothing_before_it,
    a_horizontal_splitter_names_the_panes_above_and_below,
    only_a_splitter_has_contents_beside_it,
];

const ROOT: NodeId = NodeId(0);

/// The elements of a window, each with its role, its name and its bounds.
struct Layout(&'static [(Role, &'static str, [f64; 4])], Orientation);

impl ActivationHandler for Layout {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let ids = (1..=self.0.len() as u64).map(NodeId).collect::<Vec<_>>();
        let mut root = Node::new(Role::Window);
        root.set_children(ids.clone());
        let mut nodes = vec![(ROOT, root)];
        for (id, (role, name, [x0, y0, x1, y1])) in ids.into_iter().zip(self.0) {
            let mut node = Node::new(*role);
            node.set_label(*name);
            node.set_bounds(Rect::new(*x0, *y0, *x1, *y1));
            if *role == Role::Splitter {
                node.set_orientation(self.1);
            }
            nodes.push((id, node));
        }
        Some(TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        })
    }
}

struct NoActions;

impl ActionHandler for NoActions {
    fn do_action(&mut self, _: ActionRequest) {}
}

fn title(element: &AnyObject) -> String {
    let title: Option<Id<NSString>> = unsafe { msg_send_id![element, accessibilityTitle] };
    title.map(|title| title.to_string()).unwrap_or_default()
}

/// For each element its name and the names of what is before and after it.
fn beside(layout: Layout) -> Vec<(String, Vec<String>, Vec<String>)> {
    let view = new_view();
    let _adapter = unsafe {
        SubclassingAdapter::new(&*view as *const NSView as *mut c_void, layout, NoActions)
    };
    let names = |contents: Option<Id<NSArray<AnyObject>>>| {
        contents.map_or_else(Vec::new, |contents| {
            contents
                .to_vec_retained()
                .iter()
                .map(|element| title(element))
                .collect()
        })
    };
    let top: Id<NSArray<AnyObject>> = unsafe { msg_send_id![&view, accessibilityChildren] };
    let window = top.first_retained().expect("the root window");
    let contents: Id<NSArray<AnyObject>> = unsafe { msg_send_id![&*window, accessibilityChildren] };
    contents
        .to_vec_retained()
        .iter()
        .map(|element| {
            let element = &**element;
            unsafe {
                (
                    title(element),
                    names(msg_send_id![element, accessibilityPreviousContents]),
                    names(msg_send_id![element, accessibilityNextContents]),
                )
            }
        })
        .collect()
}

fn named(name: &str, before: &[&str], after: &[&str]) -> (String, Vec<String>, Vec<String>) {
    let owned = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
    (name.to_owned(), owned(before), owned(after))
}

const WORKSPACE: &[(Role, &str, [f64; 4])] = &[
    // Nearer to the first divider than either pane, and below both.
    (Role::Button, "Note", [150.0, 510.0, 199.5, 530.0]),
    (Role::Pane, "Files", [0.0, 0.0, 197.0, 500.0]),
    (Role::Splitter, "Files divider", [197.0, 0.0, 203.0, 500.0]),
    (Role::Pane, "Inspector", [700.0, 0.0, 1000.0, 500.0]),
    (Role::Splitter, "Inspector divider", [697.0, 0.0, 703.0, 500.0]),
    (Role::Pane, "Archive", [203.0, 0.0, 697.0, 500.0]),
];

fn a_splitter_names_the_panes_beside_it() {
    let found = beside(Layout(WORKSPACE, Orientation::Vertical));
    assert_eq!(found[2], named("Files divider", &["Files"], &["Archive"]));
    assert_eq!(found[4], named("Inspector divider", &["Archive"], &["Inspector"]));
}

/// VoiceOver calls this splitter collapsed, and that is right.
fn a_splitter_at_the_edge_has_nothing_before_it() {
    let found = beside(Layout(
        &[
            (Role::Splitter, "Files divider", [0.0, 0.0, 3.0, 500.0]),
            (Role::Pane, "Archive", [3.0, 0.0, 700.0, 500.0]),
        ],
        Orientation::Vertical,
    ));
    assert_eq!(found[0], named("Files divider", &[], &["Archive"]));
}

fn a_horizontal_splitter_names_the_panes_above_and_below() {
    let found = beside(Layout(
        &[
            (Role::Pane, "List", [0.0, 0.0, 500.0, 100.0]),
            (Role::Splitter, "Divider", [0.0, 98.0, 500.0, 102.0]),
            (Role::Pane, "Preview", [0.0, 102.0, 500.0, 400.0]),
        ],
        Orientation::Horizontal,
    ));
    assert_eq!(found[1], named("Divider", &["List"], &["Preview"]));
}

fn only_a_splitter_has_contents_beside_it() {
    let found = beside(Layout(WORKSPACE, Orientation::Vertical));
    for pane in [1, 3, 5] {
        assert!(found[pane].1.is_empty() && found[pane].2.is_empty(), "{:?}", found[pane]);
    }
}
