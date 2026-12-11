// ArcForge addition: panes are groups, and a pane without a name is left out.

use std::ffi::c_void;

use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Role, TreeId, TreeInfo,
    TreeUpdate,
};
use accesskit_macos::SubclassingAdapter;
use objc2::msg_send_id;
use objc2::rc::Id;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSView;
use objc2_foundation::{NSArray, NSString};

use crate::harness::{Test, tests};
use crate::util::new_view;

pub const TESTS: &[Test] = tests![a_named_pane_is_a_group_and_an_unnamed_one_is_left_out];

const ROOT: NodeId = NodeId(0);
const FILES: NodeId = NodeId(1);
const FOOTER: NodeId = NodeId(2);
const INSIDE: NodeId = NodeId(3);
const OUTSIDE: NodeId = NodeId(4);

struct Panes;

impl ActivationHandler for Panes {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let pane = |children: &[NodeId]| {
            let mut node = Node::new(Role::Pane);
            node.set_children(children);
            node
        };
        let button = |label: &str| {
            let mut node = Node::new(Role::Button);
            node.set_label(label);
            node
        };
        let mut root = Node::new(Role::Window);
        root.set_children([FILES, FOOTER]);
        let mut files = pane(&[INSIDE]);
        files.set_label("Files");
        Some(TreeUpdate {
            nodes: vec![
                (ROOT, root),
                (FILES, files),
                (FOOTER, pane(&[OUTSIDE])),
                (INSIDE, button("Pin")),
                (OUTSIDE, button("Status")),
            ],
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

fn a_named_pane_is_a_group_and_an_unnamed_one_is_left_out() {
    let view = new_view();
    let _adapter = unsafe {
        SubclassingAdapter::new(&*view as *const NSView as *mut c_void, Panes, NoActions)
    };
    // The view has one child, the group for the root window.
    let top: Id<NSArray<AnyObject>> = unsafe { msg_send_id![&*view, accessibilityChildren] };
    let window = top.first_retained().expect("the root window");
    let panes: Id<NSArray<AnyObject>> = unsafe { msg_send_id![&*window, accessibilityChildren] };
    let described = panes
        .to_vec_retained()
        .iter()
        .map(|element| unsafe {
            let role: Id<NSString> = msg_send_id![&**element, accessibilityRole];
            let label: Option<Id<NSString>> = msg_send_id![&**element, accessibilityLabel];
            let title: Option<Id<NSString>> = msg_send_id![&**element, accessibilityTitle];
            let name = label
                .map(|label| label.to_string())
                .filter(|label| !label.is_empty())
                .or_else(|| title.map(|title| title.to_string()))
                .unwrap_or_default();
            (role.to_string(), name)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        described,
        [
            ("AXGroup".to_owned(), "Files".to_owned()),
            ("AXButton".to_owned(), "Status".to_owned()),
        ]
    );
}
