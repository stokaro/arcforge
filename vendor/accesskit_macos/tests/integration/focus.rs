// ArcForge addition: the keyboard goes between an AppKit control and the view.

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;

use accesskit::{
    Action, ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Role, TreeId, TreeInfo,
    TreeUpdate,
};
use accesskit_macos::SubclassingAdapter;
use objc2::rc::Id;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, msg_send_id};
use objc2_app_kit::{NSResponder, NSView, NSWindow};
use objc2_foundation::NSArray;

use crate::harness::{Test, tests};
use crate::util::{new_view, new_window};

pub const TESTS: &[Test] = tests![a_focus_request_takes_the_keyboard_from_an_appkit_control];

const ROOT: NodeId = NodeId(0);
const LIST: NodeId = NodeId(1);
const IMAGE: NodeId = NodeId(2);

/// A list that has the focus, and an image that cannot have it.
struct Focused;

impl ActivationHandler for Focused {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let mut root = Node::new(Role::Window);
        root.set_children([LIST, IMAGE]);
        let mut list = Node::new(Role::Tree);
        list.set_label("Archive contents");
        list.add_action(Action::Focus);
        let mut image = Node::new(Role::Image);
        image.set_label("preview");
        Some(TreeUpdate {
            nodes: vec![(ROOT, root), (LIST, list), (IMAGE, image)],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: LIST,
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

fn children(element: &AnyObject) -> Vec<Id<AnyObject>> {
    let children: Id<NSArray<AnyObject>> =
        unsafe { msg_send_id![element, accessibilityChildren] };
    children.to_vec_retained()
}

fn has_keyboard(window: &NSWindow, view: &NSView) -> bool {
    let view: &NSResponder = view;
    window
        .firstResponder()
        .is_some_and(|responder| std::ptr::eq(&*responder, view))
}

fn a_focus_request_takes_the_keyboard_from_an_appkit_control() {
    let (window, content) = new_window();
    let view = new_view();
    let button: Id<NSView> = unsafe { msg_send_id![class!(NSButton), new] };
    unsafe {
        content.addSubview(&view);
        content.addSubview(&button);
    }
    let requests = Requests::default();
    let mut adapter = unsafe {
        SubclassingAdapter::new(
            &*view as *const NSView as *mut c_void,
            Focused,
            requests.clone(),
        )
    };
    let root = children(&view);
    let elements = children(&root[0]);
    let [list, image] = &elements[..] else {
        panic!("two elements, not {}", elements.len());
    };
    if let Some(events) = adapter.update_view_focus_state(true) {
        events.raise();
    }
    let focused = || -> bool { unsafe { msg_send![&**list, isAccessibilityFocused] } };
    let focus = |element: &AnyObject| {
        let _: () = unsafe { msg_send![element, setAccessibilityFocused: true] };
    };

    assert!(window.makeFirstResponder(Some(&view)));
    assert!(focused());

    assert!(window.makeFirstResponder(Some(&button)));
    assert!(!focused());

    focus(image);
    assert!(has_keyboard(&window, &button));
    assert!(requests.0.borrow().is_empty());

    focus(list);
    assert!(has_keyboard(&window, &view));
    assert_eq!(*requests.0.borrow(), [(Action::Focus, LIST)]);
    assert!(focused());
}
