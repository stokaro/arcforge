// ArcForge addition: a tooltip is not an element.

use std::ffi::c_void;

use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Role, TreeId, TreeInfo,
    TreeUpdate,
};
use accesskit_macos::SubclassingAdapter;
use objc2::rc::Id;
use objc2::runtime::AnyObject;
use objc2::{msg_send, msg_send_id};
use objc2_app_kit::NSView;
use objc2_foundation::{NSArray, NSString};

use crate::harness::{Test, tests};
use crate::util::new_view;

pub const TESTS: &[Test] = tests![a_control_is_the_same_with_and_without_its_tooltip];

const ROOT: NodeId = NodeId(0);
const BACK: NodeId = NodeId(1);
const TOOLTIP: NodeId = NodeId(2);
const FRAME: NodeId = NodeId(3);
const TEXT: NodeId = NodeId(4);
const GROUP: NodeId = NodeId(5);
const INSIDE: NodeId = NodeId(6);

fn button(children: &[NodeId]) -> Node {
    let mut node = Node::new(Role::Button);
    node.set_label("Back");
    node.set_description("Nothing to go back to");
    node.set_children(children);
    node
}

/// A button and a group with one child. With a tooltip, the button has it as a
/// child, as egui adds it.
fn tree(tooltip: bool) -> TreeUpdate {
    let mut root = Node::new(Role::Window);
    root.set_children([BACK, GROUP]);
    let mut group = Node::new(Role::Group);
    group.set_label("Archive");
    group.set_children([INSIDE]);
    let mut text = Node::new(Role::Label);
    text.set_value("Nothing to go back to");
    let mut frame = Node::new(Role::GenericContainer);
    frame.set_children([TEXT]);
    let mut around = Node::new(Role::Tooltip);
    around.set_children([FRAME]);
    let mut nodes = vec![
        (ROOT, root),
        (BACK, button(if tooltip { &[TOOLTIP] } else { &[] })),
        (GROUP, group),
        (INSIDE, button(&[])),
    ];
    if tooltip {
        nodes.extend([(TOOLTIP, around), (FRAME, frame), (TEXT, text)]);
    }
    TreeUpdate {
        nodes,
        tree: Some(TreeInfo::new(ROOT)),
        tree_id: TreeId::ROOT,
        focus: ROOT,
    }
}

struct Initial;

impl ActivationHandler for Initial {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(tree(false))
    }
}

struct NoActions;

impl ActionHandler for NoActions {
    fn do_action(&mut self, _request: ActionRequest) {}
}

fn children(element: &AnyObject) -> Vec<Id<AnyObject>> {
    let children: Id<NSArray<AnyObject>> =
        unsafe { msg_send_id![element, accessibilityChildren] };
    children.to_vec_retained()
}

fn a_control_is_the_same_with_and_without_its_tooltip() {
    let view = new_view();
    let mut adapter = unsafe {
        SubclassingAdapter::new(&*view as *const NSView as *mut c_void, Initial, NoActions)
    };
    let describe = || {
        let mut top = children(&view);
        while top.len() == 1 {
            top = children(&top[0]);
        }
        top.iter()
            .map(|element| unsafe {
                let role: Id<NSString> = msg_send_id![&**element, accessibilityRole];
                let is_element: bool = msg_send![&**element, isAccessibilityElement];
                let help: Option<Id<NSString>> = msg_send_id![&**element, accessibilityHelp];
                let help = help.map(|help| help.to_string());
                (role.to_string(), is_element, help, children(element).len())
            })
            .collect::<Vec<_>>()
    };
    let help = Some("Nothing to go back to".to_owned());
    let expected = [
        ("AXButton".to_owned(), true, help, 0),
        ("AXGroup".to_owned(), true, None, 1),
    ];
    assert_eq!(describe(), expected);
    for tooltip in [true, false] {
        if let Some(events) = adapter.update_if_active(|| tree(tooltip)) {
            events.raise();
        }
        assert_eq!(describe(), expected, "tooltip on screen: {tooltip}");
    }
}
