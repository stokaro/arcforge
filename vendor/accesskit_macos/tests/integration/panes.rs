// ArcForge addition: panes are groups, and a pane without a name is left out.

use std::ffi::c_void;

use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Rect, Role, TreeId, TreeInfo,
    TreeUpdate,
};
use accesskit_macos::SubclassingAdapter;
use objc2::{class, msg_send, msg_send_id};
use objc2::rc::Id;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSView, NSWindow};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};

use crate::harness::{Test, tests};
use crate::util::new_view;

pub const TESTS: &[Test] = tests![
    a_named_pane_is_a_group_and_an_unnamed_one_is_left_out,
    a_pane_has_a_frame_only_when_the_application_gives_it_bounds,
];

const ROOT: NodeId = NodeId(0);
const FILES: NodeId = NodeId(1);
const FOOTER: NodeId = NodeId(2);
const INSIDE: NodeId = NodeId(3);
const OUTSIDE: NodeId = NodeId(4);
const PLACED: NodeId = NodeId(5);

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
        root.set_children([FILES, FOOTER, PLACED]);
        let mut files = pane(&[INSIDE]);
        files.set_label("Files");
        let mut placed = pane(&[]);
        placed.set_label("Archive");
        placed.set_bounds(Rect::new(10.0, 20.0, 110.0, 70.0));
        Some(TreeUpdate {
            nodes: vec![
                (ROOT, root),
                (FILES, files),
                (FOOTER, pane(&[OUTSIDE])),
                (PLACED, placed),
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

/// The elements inside the group of the root window.
fn window_contents(view: &NSView) -> Vec<Id<AnyObject>> {
    // The view has one child, the group for the root window.
    let top: Id<NSArray<AnyObject>> = unsafe { msg_send_id![view, accessibilityChildren] };
    let window = top.first_retained().expect("the root window");
    let contents: Id<NSArray<AnyObject>> =
        unsafe { msg_send_id![&*window, accessibilityChildren] };
    contents.to_vec_retained()
}

fn a_named_pane_is_a_group_and_an_unnamed_one_is_left_out() {
    let view = new_view();
    let _adapter = unsafe {
        SubclassingAdapter::new(&*view as *const NSView as *mut c_void, Panes, NoActions)
    };
    let described = window_contents(&view)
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
            ("AXGroup".to_owned(), "Archive".to_owned()),
        ]
    );
}

/// An element without bounds reports an empty frame. The application gives
/// its panes bounds, because the VoiceOver cursor has no place to go to in an
/// empty one.
fn a_pane_has_a_frame_only_when_the_application_gives_it_bounds() {
    let view = new_view();
    // A frame is in screen coordinates, so the view needs a window. It is
    // never shown.
    let area = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(200.0, 200.0));
    let window: Id<NSWindow> = unsafe {
        const BORDERLESS: usize = 0;
        const BUFFERED: usize = 2;
        let window: Id<NSWindow> = msg_send_id![
            msg_send_id![class!(NSWindow), alloc],
            initWithContentRect: area,
            styleMask: BORDERLESS,
            backing: BUFFERED,
            defer: true
        ];
        let _: () = msg_send![&*window, setReleasedWhenClosed: false];
        window
    };
    window.setContentView(Some(&view));
    let scale = window.backingScaleFactor();
    let _adapter = unsafe {
        SubclassingAdapter::new(&*view as *const NSView as *mut c_void, Panes, NoActions)
    };
    let sizes = window_contents(&view)
        .iter()
        .map(|element| unsafe {
            let frame: NSRect = msg_send![&**element, accessibilityFrame];
            (frame.size.width * scale, frame.size.height * scale)
        })
        .collect::<Vec<_>>();
    assert_eq!(sizes[0], (0.0, 0.0), "Files has no bounds");
    assert_eq!(sizes[2], (100.0, 50.0), "Archive has bounds");
}
