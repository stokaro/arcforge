// ArcForge addition: the state, level and index of outline rows.

use std::{cell::RefCell, ffi::c_void, rc::Rc};

use accesskit::{
    Action, ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Role, TreeId, TreeInfo,
    TreeUpdate,
};
use accesskit_macos::SubclassingAdapter;
use objc2::rc::Id;
use objc2::runtime::{AnyObject, Sel};
use objc2::{msg_send, msg_send_id, sel};
use objc2_app_kit::NSView;
use objc2_foundation::NSArray;

use crate::harness::{Test, tests};
use crate::util::new_view;

pub const TESTS: &[Test] = tests![
    rows_report_their_state_level_and_index,
    a_row_is_disclosed_only_when_that_changes_it,
];

const ROOT: NodeId = NodeId(0);
const OUTLINE: NodeId = NodeId(1);
const OPEN: NodeId = NodeId(2);
const LEAF: NodeId = NodeId(3);
const CLOSED: NodeId = NodeId(4);
const PLAIN: NodeId = NodeId(5);

fn row(level: usize, index: usize) -> Node {
    let mut node = Node::new(Role::TreeItem);
    node.set_label("row");
    node.set_level(level);
    node.set_position_in_set(index);
    node
}

struct Outline;

impl ActivationHandler for Outline {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let mut root = Node::new(Role::Window);
        root.set_children([OUTLINE]);
        let mut outline = Node::new(Role::Tree);
        outline.set_children([OPEN, LEAF, CLOSED, PLAIN]);
        let mut open = row(0, 0);
        open.set_expanded(true);
        open.add_action(Action::Collapse);
        let mut closed = row(0, 2);
        closed.set_expanded(false);
        closed.add_action(Action::Expand);
        let mut plain = Node::new(Role::TreeItem);
        plain.set_label("row of a flat list");
        Some(TreeUpdate {
            nodes: vec![
                (ROOT, root),
                (OUTLINE, outline),
                (OPEN, open),
                (LEAF, row(1, 1)),
                (CLOSED, closed),
                (PLAIN, plain),
            ],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        })
    }
}

#[derive(Clone, Default)]
struct Requests(Rc<RefCell<Vec<(Action, NodeId)>>>);

impl ActionHandler for Requests {
    fn do_action(&mut self, request: ActionRequest) {
        self.0
            .borrow_mut()
            .push((request.action, request.target_node));
    }
}

fn outline(view: &NSView) -> (SubclassingAdapter, Requests, Vec<Id<AnyObject>>) {
    let requests = Requests::default();
    let adapter = unsafe {
        SubclassingAdapter::new(
            view as *const NSView as *mut c_void,
            Outline,
            requests.clone(),
        )
    };
    let children: Id<NSArray<AnyObject>> = unsafe { msg_send_id![view, accessibilityChildren] };
    let mut element = children
        .first_retained()
        .expect("the window or the outline");
    let rows = loop {
        if allowed(&element, sel!(accessibilityRows)) {
            let rows: Id<NSArray<AnyObject>> =
                unsafe { msg_send_id![&*element, accessibilityRows] };
            break rows;
        }
        let children: Id<NSArray<AnyObject>> =
            unsafe { msg_send_id![&*element, accessibilityChildren] };
        element = children.first_retained().expect("the outline");
    };
    (adapter, requests, rows.to_vec_retained())
}

fn allowed(element: &AnyObject, selector: Sel) -> bool {
    unsafe { msg_send![element, isAccessibilitySelectorAllowed: selector] }
}

fn rows_report_their_state_level_and_index() {
    let view = new_view();
    let (_adapter, _, rows) = outline(&view);
    let state = rows
        .iter()
        .map(|row| unsafe {
            let open: bool = msg_send![&**row, isAccessibilityDisclosed];
            let level: isize = msg_send![&**row, accessibilityDisclosureLevel];
            let index: isize = msg_send![&**row, accessibilityIndex];
            (open, level, index)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        state,
        [(true, 0, 0), (false, 1, 1), (false, 0, 2), (false, 0, 0)]
    );

    let offers = |row: &AnyObject| {
        [
            sel!(isAccessibilityDisclosed),
            sel!(setAccessibilityDisclosed:),
            sel!(accessibilityDisclosureLevel),
            sel!(accessibilityIndex),
        ]
        .map(|selector| allowed(row, selector))
    };
    assert_eq!(offers(&rows[0]), [true; 4]);
    assert_eq!(
        offers(&rows[1]),
        [false, false, true, true],
        "a leaf is neither open nor closed"
    );
    assert_eq!(offers(&rows[2]), [true; 4]);
    assert_eq!(
        offers(&rows[3]),
        [false; 4],
        "no state, level or index is known"
    );
}

fn a_row_is_disclosed_only_when_that_changes_it() {
    let view = new_view();
    let (_adapter, requests, rows) = outline(&view);
    let disclose = |row: usize, open: bool| unsafe {
        let _: () = msg_send![&*rows[row], setAccessibilityDisclosed: open];
    };
    disclose(0, true);
    disclose(1, true);
    disclose(2, false);
    assert!(requests.0.borrow().is_empty());
    disclose(0, false);
    disclose(2, true);
    assert_eq!(
        *requests.0.borrow(),
        [(Action::Collapse, OPEN), (Action::Expand, CLOSED)]
    );
}
