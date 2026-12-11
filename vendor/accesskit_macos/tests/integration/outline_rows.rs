// ArcForge addition: the state, level, index and contents of outline rows.

use std::{cell::RefCell, ffi::c_void, rc::Rc, time::Duration};

use accesskit::{
    Action, ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Rect, Role, TreeId,
    TreeInfo, TreeUpdate,
};
use accesskit_macos::SubclassingAdapter;
use objc2::rc::Id;
use objc2::runtime::{AnyObject, Sel};
use objc2::{msg_send, msg_send_id, sel};
use objc2_app_kit::NSView;
use objc2_foundation::{NSArray, NSRect, NSString, ns_string};

use crate::harness::{Test, tests};
use crate::util::{new_view, new_window};

pub const TESTS: &[Test] = tests![
    rows_report_their_state_level_and_index,
    a_row_is_disclosed_only_when_that_changes_it,
    a_row_reports_the_requested_state_before_the_next_update,
    a_row_that_stays_closed_reports_it_again,
    an_open_row_reports_the_items_directly_in_it,
    an_outline_has_one_column_without_a_name,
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

/// An open folder of 40 items, of which a virtualized list has two: an open
/// folder with a file in it, and a file. Then a folder that is closed, an open
/// folder without a number, and a file.
struct PartOfAFolder;

impl ActivationHandler for PartOfAFolder {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let folder = |level, index, open, items: Option<usize>| {
            let mut node = row(level, index);
            node.set_expanded(open);
            if let Some(items) = items {
                node.set_size_of_set(items);
            }
            node
        };
        let mut rows = vec![
            folder(0, 0, true, Some(40)),
            folder(1, 1, true, Some(1)),
            row(2, 2),
            row(1, 3),
            folder(0, 41, false, Some(3)),
            folder(0, 42, true, None),
            row(0, 43),
        ];
        for (index, row) in rows.iter_mut().enumerate() {
            row.set_label(format!("row {index}"));
        }
        let mut root = Node::new(Role::Window);
        root.set_children([OUTLINE]);
        let mut outline = Node::new(Role::Tree);
        let id = |index: usize| NodeId(index as u64 + 2);
        outline.set_children((0..rows.len()).map(id).collect::<Vec<_>>());
        let mut nodes = vec![(ROOT, root), (OUTLINE, outline)];
        nodes.extend(rows.into_iter().enumerate().map(|(i, row)| (id(i), row)));
        Some(TreeUpdate {
            nodes,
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

fn outline(
    view: &NSView,
    tree: impl 'static + ActivationHandler,
) -> (SubclassingAdapter, Requests, Vec<Id<AnyObject>>) {
    let requests = Requests::default();
    let adapter = unsafe {
        SubclassingAdapter::new(
            view as *const NSView as *mut c_void,
            tree,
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
    let (_adapter, _, rows) = outline(&view, Outline);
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
    let (_adapter, requests, rows) = outline(&view, Outline);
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

fn closed_row(open: bool, label: &str) -> TreeUpdate {
    let mut closed = row(0, 2);
    closed.set_label(label);
    closed.set_expanded(open);
    closed.add_action(if open { Action::Collapse } else { Action::Expand });
    TreeUpdate {
        nodes: vec![(CLOSED, closed)],
        tree: None,
        tree_id: TreeId::ROOT,
        focus: ROOT,
    }
}

/// VoiceOver reads the state back as soon as the setter returns. If it finds
/// the old one, it asks again, and the second request finds an open row and
/// closes it.
fn a_row_reports_the_requested_state_before_the_next_update() {
    let view = new_view();
    let (mut adapter, requests, rows) = outline(&view, Outline);
    let open = || -> bool { unsafe { msg_send![&*rows[2], isAccessibilityDisclosed] } };
    let disclose = |open: bool| unsafe {
        let _: () = msg_send![&*rows[2], setAccessibilityDisclosed: open];
    };
    let mut update = |update: TreeUpdate| {
        if let Some(events) = adapter.update_if_active(|| update) {
            events.raise();
        }
    };

    disclose(true);
    assert!(open());
    disclose(true);
    assert_eq!(*requests.0.borrow(), [(Action::Expand, CLOSED)]);
    let other: bool = unsafe { msg_send![&*rows[0], isAccessibilityDisclosed] };
    assert!(other, "the other rows keep their state");

    // A frame that was on its way does not have the answer yet.
    update(closed_row(false, "renamed"));
    assert!(open());
    update(closed_row(true, "renamed"));
    assert!(open());

    // From here the application decides, for example after the Left key.
    update(closed_row(false, "renamed"));
    assert!(!open());
    update(closed_row(true, "renamed"));
    disclose(false);
    assert!(!open());
    assert_eq!(
        *requests.0.borrow(),
        [(Action::Expand, CLOSED), (Action::Collapse, CLOSED)]
    );
}

fn a_row_that_stays_closed_reports_it_again() {
    let view = new_view();
    let (_adapter, requests, rows) = outline(&view, Outline);
    let open = || -> bool { unsafe { msg_send![&*rows[2], isAccessibilityDisclosed] } };
    let disclose = || unsafe {
        let _: () = msg_send![&*rows[2], setAccessibilityDisclosed: true];
    };
    disclose();
    assert!(open());
    std::thread::sleep(Duration::from_millis(1100));
    assert!(!open(), "the application did not open the row");
    disclose();
    assert_eq!(requests.0.borrow().len(), 2);
}

fn an_open_row_reports_the_items_directly_in_it() {
    let view = new_view();
    let (_adapter, _, rows) = outline(&view, PartOfAFolder);
    let offers = rows
        .iter()
        .map(|row| allowed(row, sel!(accessibilityDisclosedRows)))
        .collect::<Vec<_>>();
    assert_eq!(
        offers,
        [true, true, false, false, false, false, false],
        "only an open folder with a known number has items"
    );

    let attribute = ns_string!("AXDisclosedRows");
    let count = |row: usize| -> usize {
        unsafe { msg_send![&*rows[row], accessibilityArrayAttributeCount: attribute] }
    };
    assert_eq!((0..rows.len()).map(count).collect::<Vec<_>>(), [
        40, 1, 0, 0, 0, 0, 0
    ]);
    let found = |found: Id<NSArray<AnyObject>>| {
        let place = |element: &Id<AnyObject>| rows.iter().position(|row| Id::as_ptr(row) == Id::as_ptr(element));
        found.to_vec_retained().iter().map(place).collect::<Vec<_>>()
    };
    let disclosed = |row: usize| -> Vec<Option<usize>> {
        found(unsafe { msg_send_id![&*rows[row], accessibilityDisclosedRows] })
    };
    assert_eq!(disclosed(0), [Some(1), Some(3)], "not the rows inside row 1");
    assert_eq!(disclosed(1), [Some(2)]);

    // A client that reads the array in parts gets the elements that exist.
    let part = |index: usize, max_count: usize| -> Vec<Option<usize>> {
        found(unsafe {
            msg_send_id![
                &*rows[0],
                accessibilityArrayAttributeValues: attribute,
                index: index,
                maxCount: max_count
            ]
        })
    };
    assert_eq!(part(0, 100), [Some(1), Some(3)]);
    assert_eq!(part(1, 1), [Some(3)]);
    assert_eq!(part(10, 30), []);

    // Other arrays are left to AppKit.
    let outline: Id<AnyObject> = unsafe { msg_send_id![&*rows[0], accessibilityParent] };
    let children = ns_string!("AXChildren");
    let count: usize =
        unsafe { msg_send![&*outline, accessibilityArrayAttributeCount: children] };
    assert_eq!(count, rows.len());
    let first: Id<NSArray<AnyObject>> = unsafe {
        msg_send_id![
            &*outline,
            accessibilityArrayAttributeValues: children,
            index: 0usize,
            maxCount: 2usize
        ]
    };
    assert_eq!(found(first), [Some(0), Some(1)]);

    // An attribute that no element has is no error and no exception, which
    // would end the process.
    let unknown = ns_string!("AXUnknownAttribute");
    for (attribute, index) in [(unknown, 0usize), (children, 100)] {
        let part: Option<Id<NSArray<AnyObject>>> = unsafe {
            msg_send_id![
                &*outline,
                accessibilityArrayAttributeValues: attribute,
                index: index,
                maxCount: 1usize
            ]
        };
        assert_eq!(part.map_or(0, |part| part.len()), 0);
    }
    let count: usize =
        unsafe { msg_send![&*outline, accessibilityArrayAttributeCount: unknown] };
    assert_eq!(count, 0);
}

/// VoiceOver enters an outline without a selected row only if it has a column
/// or its rows have cells.
fn an_outline_has_one_column_without_a_name() {
    struct Bounds;
    impl ActivationHandler for Bounds {
        fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
            let mut update = Outline.request_initial_tree()?;
            for (id, node) in &mut update.nodes {
                if *id == OUTLINE {
                    node.set_bounds(Rect::new(10.0, 20.0, 110.0, 220.0));
                }
            }
            Some(update)
        }
    }

    let (window, view) = new_window();
    let (_adapter, requests, rows) = outline(&view, Bounds);
    let outline: Id<AnyObject> = unsafe { msg_send_id![&*rows[0], accessibilityParent] };
    assert!(allowed(&outline, sel!(accessibilityColumns)));
    assert!(allowed(&outline, sel!(accessibilityVisibleColumns)));
    let columns: Id<NSArray<AnyObject>> = unsafe { msg_send_id![&*outline, accessibilityColumns] };
    let visible: Id<NSArray<AnyObject>> =
        unsafe { msg_send_id![&*outline, accessibilityVisibleColumns] };
    assert_eq!((columns.len(), visible.len()), (1, 1));
    let column = columns.first_retained().expect("the column");
    assert_eq!(
        Id::as_ptr(&column),
        Id::as_ptr(&visible.first_retained().expect("the visible column")),
        "a client keeps one element"
    );

    let role: Id<NSString> = unsafe { msg_send_id![&*column, accessibilityRole] };
    assert_eq!(role.to_string(), "AXColumn");
    let parent: Id<AnyObject> = unsafe { msg_send_id![&*column, accessibilityParent] };
    assert_eq!(Id::as_ptr(&parent), Id::as_ptr(&outline));
    let frame = |element: &AnyObject| -> NSRect { unsafe { msg_send![element, accessibilityFrame] } };
    assert_eq!(frame(&column), frame(&outline));
    assert_eq!(frame(&column).size.width * window.backingScaleFactor(), 100.0);
    assert!(!allowed(&column, sel!(accessibilityTitle)));
    assert!(!allowed(&column, sel!(setAccessibilitySelected:)));

    // The column is not one of the outline's children, and a row has none.
    let children = |element: &AnyObject| -> usize {
        let children: Id<NSArray<AnyObject>> =
            unsafe { msg_send_id![element, accessibilityChildren] };
        children.len()
    };
    assert_eq!(children(&outline), rows.len());
    assert_eq!(children(&rows[0]), 0);
    assert!(!allowed(&rows[0], sel!(accessibilityColumns)));
    assert!(requests.0.borrow().is_empty(), "reading the column asks for nothing");
}
