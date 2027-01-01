// ArcForge addition: VoiceOver reads the state and the kind of a list box
// option.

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

pub const TESTS: &[Test] = tests![an_option_says_that_it_is_selected_and_what_it_is];

const ROOT: NodeId = NodeId(0);

struct Options;

impl ActivationHandler for Options {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let option = |name: &str, selected, kind: Option<&str>| {
            let mut node = Node::new(Role::ListBoxOption);
            node.set_label(name);
            node.set_selected(selected);
            if let Some(kind) = kind {
                node.set_role_description(kind);
            }
            node
        };
        let mut text = Node::new(Role::Label);
        text.set_value("Icons");
        let ids = [1, 2, 3, 4, 5].map(NodeId);
        let mut root = Node::new(Role::Window);
        root.set_children(ids);
        let nodes = [
            option("Documents", true, Some("folder")),
            option("Survey", false, Some("folder")),
            option("README.txt", true, None),
            option("Notes.txt", false, None),
            text,
        ];
        Some(TreeUpdate {
            nodes: [(ROOT, root)]
                .into_iter()
                .chain(ids.into_iter().zip(nodes))
                .collect(),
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

/// The name stays the value of the element. VoiceOver reads the title after
/// it.
fn an_option_says_that_it_is_selected_and_what_it_is() {
    let view = new_view();
    let _adapter = unsafe {
        SubclassingAdapter::new(&*view as *const NSView as *mut c_void, Options, NoActions)
    };
    let top: Id<NSArray<AnyObject>> = unsafe { msg_send_id![&view, accessibilityChildren] };
    let window = top.first_retained().expect("the root window");
    let contents: Id<NSArray<AnyObject>> = unsafe { msg_send_id![&*window, accessibilityChildren] };
    let found = contents
        .to_vec_retained()
        .iter()
        .map(|element| unsafe {
            let value: Option<Id<NSString>> = msg_send_id![&**element, accessibilityValue];
            let title: Option<Id<NSString>> = msg_send_id![&**element, accessibilityTitle];
            (
                value.unwrap().to_string(),
                title.map(|title| title.to_string()),
            )
        })
        .collect::<Vec<_>>();
    let said = |name: &str, title: Option<&str>| (name.to_owned(), title.map(str::to_owned));
    assert_eq!(
        found,
        [
            said("Documents", Some("selected, folder")),
            said("Survey", Some("folder")),
            said("README.txt", Some("selected")),
            said("Notes.txt", None),
            said("Icons", None),
        ]
    );
}
