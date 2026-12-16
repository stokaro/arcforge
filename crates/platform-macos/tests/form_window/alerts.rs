//! Press Return in the real read-only view. This uses a hidden owner like
//! the other form tests and sends no event to the desktop.
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use arcforge_platform_macos::{Alert, Appearance, InputReview, review_inputs, show_alert};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSAppearanceNameAqua, NSButton, NSEventModifierFlags, NSTextView, NSView};

use super::{Test, drive, pictures};

pub(crate) const TESTS: &[Test] = &[
    ("return_in_the_review_preserves_the_sheet_default", lists),
    ("return_in_disclosed_details_preserves_cancel", details),
];

fn lists(mtm: MainThreadMarker) {
    check(mtm, false, "Delete", "Cancel", true);
    check(mtm, false, "Next Page", "OK", true);
    check(mtm, false, "Choose Destination…", "Cancel", false);
}

fn details(mtm: MainThreadMarker) {
    check(mtm, true, "Discard", "Cancel", true);
}

fn check(
    mtm: MainThreadMarker,
    disclose: bool,
    action: &str,
    dismiss: &str,
    dismiss_is_default: bool,
) {
    // SAFETY: AppKit provides this immutable name on the main thread.
    let window = pictures::owner(mtm, unsafe { NSAppearanceNameAqua });
    let parent = pictures::handle(&window);
    let response = Rc::new(Cell::new(None));
    let answer = {
        let response = Rc::clone(&response);
        move |result| response.set(Some(result))
    };
    if disclose {
        show_alert(
            Some(parent),
            Alert {
                question: "Keep the changes?",
                detail: "Review the affected files.",
                details: Some("notes.txt"),
                actions: &[action],
                dismiss,
                dismiss_is_default,
                warning: true,
                destructive: Some(0),
                appearance: Appearance::System,
                close_requested: None,
            },
            answer,
        )
        .unwrap();
    } else {
        review_inputs(
            parent,
            InputReview {
                heading: "Review",
                summary: "The following files are included.",
                entries: "notes.txt",
                actions: &[action],
                dismiss,
                dismiss_is_default,
                warning: false,
                close_requested: None,
            },
            answer,
        )
        .unwrap();
    }
    drive::wait();
    // With a hidden owner, AppKit may not publish attachedSheet on the
    // parent. The child still identifies its own sheet parent.
    let sheet = objc2_app_kit::NSApplication::sharedApplication(mtm)
        .windows()
        .into_iter()
        .find(|child| {
            child
                .sheetParent()
                .is_some_and(|parent| std::ptr::eq(&*parent, &*window))
        })
        .expect("the owner's sheet");
    let root = sheet.contentView().unwrap();
    if disclose {
        let details = find(&root, &|view| {
            view.downcast_ref::<NSButton>()
                .is_some_and(|button| button.title().to_string() == "Details")
        })
        .unwrap()
        .downcast::<NSButton>()
        .unwrap();
        drive::send(&details);
        drive::wait();
    }
    let text = find(&root, &|view| {
        view.downcast_ref::<NSTextView>()
            .is_some_and(|text| text.string().to_string() == "notes.txt")
    })
    .unwrap()
    .downcast::<NSTextView>()
    .unwrap();
    assert!(!text.isHiddenOrHasHiddenAncestor());
    assert!(text.isSelectable() && !text.isEditable());
    assert!(sheet.makeFirstResponder(Some(&text)));
    let event = drive::key(&sheet, "\r", 36, NSEventModifierFlags::empty());
    text.keyDown(&event);
    let limit = Instant::now() + Duration::from_secs(2);
    while response.get().is_none() && Instant::now() < limit {
        drive::wait();
    }
    let result = response.get();
    if result.is_none() {
        window.endSheet(&sheet);
        drive::wait();
    }
    assert_eq!(
        result,
        Some((!dismiss_is_default).then_some(0)),
        "{action} and {dismiss}"
    );
    assert!(!window.isVisible());
}

fn find(root: &NSView, matches: &impl Fn(&NSView) -> bool) -> Option<Retained<NSView>> {
    root.subviews().into_iter().find_map(|view| {
        if matches(&view) {
            Some(view)
        } else {
            find(&view, matches)
        }
    })
}
