//! Run the sheet menus through AppKit validation before selecting an item.
//! Sending the control action alone bypasses disabled menu items.
use arcforge_platform_macos::{
    Command, Edition, ExtractionForm, ExtractionFormAction, ExtractionPolicyControl,
    FilenameReviewAction, FilenameReviewForm, NativeShell,
};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSAccessibility, NSAppearanceNameAqua, NSPopUpButton, NSView};
use raw_window_handle::WindowHandle;

use super::{Test, drive, pictures};

pub(crate) const TESTS: &[Test] = &[
    ("filename_review_menu_choices_survive_validation", filenames),
    ("extraction_menu_choices_survive_validation", extraction),
];

fn with_sheet(
    mtm: MainThreadMarker,
    show: impl FnOnce(&NativeShell),
    check: impl FnOnce(&NativeShell, &NSView),
) {
    // SAFETY: AppKit provides this immutable name on the main thread.
    let window = pictures::owner(mtm, unsafe { NSAppearanceNameAqua });
    // SAFETY: The owner retains this content view until the shell is dropped.
    let handle = unsafe { WindowHandle::borrow_raw(pictures::handle(&window)) };
    let shell = NativeShell::attach_document(&handle, Edition::default(), false, || {}).unwrap();
    show(&shell);
    drive::wait();
    let sheet = drive::sheet(mtm, &window);
    check(&shell, &sheet.contentView().unwrap());
    assert!(!window.isVisible());
}

fn validated(root: &NSView, title: &str, enabled: &[bool]) -> Retained<NSPopUpButton> {
    let popup = root
        .subviews()
        .into_iter()
        .filter_map(|view| view.downcast::<NSPopUpButton>().ok())
        .find(|popup| {
            popup
                .accessibilityLabel()
                .is_some_and(|s| s.to_string() == title)
        })
        .unwrap_or_else(|| panic!("missing {title}"));
    let menu = popup.menu().unwrap();
    menu.update();
    assert!(popup.isEnabled(), "{title}");
    let states: Vec<_> = menu
        .itemArray()
        .iter()
        .map(|item| item.isEnabled())
        .collect();
    assert_eq!(states, enabled, "{title}");
    popup
}

fn filenames(mtm: MainThreadMarker) {
    with_sheet(
        mtm,
        |shell| {
            shell.update_filename_review(Some(FilenameReviewForm {
                conversion: false,
                scopes: &["All entries".into(), "Selection".into()],
                scope: 0,
                encodings: &["Automatic".into(), "UTF-8".into()],
                encoding: 0,
                recovery: false,
                can_recover: false,
                remember: false,
                can_remember: false,
                can_forget: false,
                applying: false,
                can_apply: true,
                summary: "",
                rows: None,
            }));
        },
        |shell, root| {
            let encoding = validated(root, "Encoding", &[true, true]);
            validated(root, "Scope", &[true, true]);
            encoding.selectItemAtIndex(1);
            drive::send(&encoding);
            assert!(
                shell
                    .drain_commands()
                    .contains(&Command::FilenameReview(FilenameReviewAction::Encoding(1)))
            );
            shell.update_filename_review(None);
        },
    );
}

fn extraction(mtm: MainThreadMarker) {
    with_sheet(
        mtm,
        |shell| {
            shell.update_extraction_form(Some(ExtractionForm {
                serial: 12,
                title: "Extract",
                parent: "Documents",
                parent_name: "Documents",
                all: true,
                selected: 0,
                total: 3,
                new_folder: false,
                folder_name: "Notes",
                flatten: false,
                skip_empty_folders: false,
                policies: &[ExtractionPolicyControl {
                    slot: 0,
                    title: "Files",
                    choices: &["Keep Both", "Skip"],
                    selected: 0,
                }],
                note: "",
                folder_error: None,
                limits: "",
                action: "Extract",
                can_continue: true,
            }));
        },
        |shell, root| {
            validated(root, "Scope", &[false, true]);
            validated(root, "Placement", &[true, true]);
            let policy = validated(root, "Files", &[true, true]);
            policy.selectItemAtIndex(1);
            drive::send(&policy);
            assert!(shell.drain_commands().contains(&Command::ExtractionForm {
                serial: 12,
                action: ExtractionFormAction::ConflictChoice { slot: 0, choice: 1 },
            }));
            shell.update_extraction_form(None);
        },
    );
}
