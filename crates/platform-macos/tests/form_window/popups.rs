//! Run the sheet menus through AppKit validation before selecting an item.
//! Sending the control action alone bypasses disabled menu items.
use arcforge_platform_macos::{
    Command, Edition, ExtractionFilter, ExtractionForm, ExtractionFormAction,
    ExtractionPolicyControl, FilenameReviewAction, FilenameReviewForm, FilenameReviewRows,
    NativeShell,
};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAccessibility, NSAppearanceNameAqua, NSButton, NSPopUpButton, NSTextField, NSView,
};
use raw_window_handle::WindowHandle;

use super::{Test, drive, pictures};

pub(crate) const TESTS: &[Test] = &[
    ("filename_review_menu_choices_survive_validation", filenames),
    ("extraction_menu_choices_survive_validation", extraction),
    ("conflict_menu_choices_skip_the_placeholder", conflict),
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
    use objc2_app_kit::{NSScrollView, NSTableView, NSTextView};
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
                rows: Some(FilenameReviewRows {
                    identity: 1,
                    count: 1,
                    path: Box::new(|_, _| Some("Route.txt".into())),
                    detail: Box::new(|row| {
                        (row == 0).then(|| "Original bytes for Route.txt".into())
                    }),
                }),
            }));
        },
        |shell, root| {
            let encoding = validated(root, "Encoding", &[true, true]);
            validated(root, "Scope", &[true, true]);
            let documents: Vec<_> = root
                .subviews()
                .into_iter()
                .filter_map(|view| view.downcast::<NSScrollView>().ok()?.documentView())
                .collect();
            let paths = documents
                .iter()
                .find_map(|view| view.downcast_ref::<NSTableView>())
                .unwrap();
            let detail = documents
                .iter()
                .find_map(|view| view.downcast_ref::<NSTextView>())
                .unwrap();
            assert_eq!(
                paths.selectedRow(),
                0,
                "Show the first path's evidence when the sheet opens"
            );
            assert_eq!(detail.string().to_string(), "Original bytes for Route.txt");
            assert!(detail.enclosingScrollView().unwrap().contentSize().height >= 90.0);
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
    let names = ["Custom".to_owned(), "Saved – Custom".to_owned()];
    let update = |shell: &NativeShell,
                  selected: Option<usize>,
                  can_filter,
                  can_choose_after,
                  after,
                  compact: Option<usize>| {
        shell.update_extraction_form(Some(ExtractionForm {
            can_choose_after,
            after,
            filter: selected.map(|selected| ExtractionFilter {
                names: &names,
                selected,
                include: "*.png",
                exclude: "First light.png",
            }),
            filter_active: can_choose_after,
            can_filter,
            expanded: compact.is_none(),
            serial: 12,
            title: "Extract",
            parent: "Documents",
            parent_name: "Documents",
            all: true,
            selected: compact.unwrap_or(0),
            total: 5,
            new_folder: false,
            folder_name: "Notes",
            flatten: false,
            skip_empty_folders: false,
            keep_download_mark: true,
            show_limits: false,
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
    };
    let show = |shell: &NativeShell, selected, can_filter| {
        update(shell, selected, can_filter, false, None, None)
    };
    with_sheet(
        mtm,
        |shell| show(shell, None, true),
        |shell, root| {
            validated(root, "Scope", &[false, true]);
            validated(root, "Placement", &[true, true]);
            let button = |title: &str| {
                root.subviews()
                    .into_iter()
                    .filter_map(|view| view.downcast::<NSButton>().ok())
                    .find(|button| button.title().to_string() == title && !button.isHidden())
                    .unwrap_or_else(|| panic!("missing {title}"))
            };
            let all = button("Show All…");
            let mark = button("Keep the download mark");
            let empty = button("Leave out empty folders").frame();
            assert!(empty.origin.x + empty.size.width <= mark.frame().origin.x);
            assert_eq!(mark.state(), objc2_app_kit::NSControlStateValueOn);
            mark.setState(objc2_app_kit::NSControlStateValueOff);
            drive::send(&mark);
            assert!(shell.drain_commands().contains(&Command::ExtractionForm {
                serial: 12,
                action: ExtractionFormAction::KeepDownloadMark(false),
            }));
            let filters = button("Filters…");
            let limits = button("Show Extraction Limits");
            limits.setState(objc2_app_kit::NSControlStateValueOn);
            drive::send(&limits);
            assert!(shell.drain_commands().contains(&Command::ExtractionForm {
                serial: 12,
                action: ExtractionFormAction::ShowLimits(true),
            }));
            assert!(
                limits.frame().origin.x + limits.frame().size.width <= filters.frame().origin.x
            );
            assert!(filters.frame().origin.y >= all.frame().origin.y + all.frame().size.height);
            drive::send(&filters);
            assert!(shell.drain_commands().contains(&Command::ExtractionForm {
                serial: 12,
                action: ExtractionFormAction::EditFilter,
            }));
            let left = button("Fewer Options").frame();
            let right = button("Cancel").frame();
            assert!(all.isEnabled());
            assert!(left.origin.x + left.size.width <= all.frame().origin.x);
            assert!(all.frame().origin.x + all.frame().size.width <= right.origin.x);
            drive::send(&all);
            assert!(shell.drain_commands().contains(&Command::ExtractionForm {
                serial: 12,
                action: ExtractionFormAction::ShowAll,
            }));
            let policy = validated(root, "Files", &[true, true]);
            policy.selectItemAtIndex(1);
            drive::send(&policy);
            assert!(shell.drain_commands().contains(&Command::ExtractionForm {
                serial: 12,
                action: ExtractionFormAction::ConflictChoice { slot: 0, choice: 1 },
            }));
            show(shell, Some(0), true);
            let field = |name: &str| {
                root.subviews()
                    .into_iter()
                    .filter_map(|view| view.downcast::<NSTextField>().ok())
                    .find(|view| {
                        view.accessibilityLabel()
                            .is_some_and(|label| label.to_string() == name)
                            && view.isEditable()
                    })
                    .unwrap_or_else(|| panic!("missing {name}"))
            };
            let include = field("Include");
            let exclude = field("Exclude");
            assert!(!include.isHidden() && !exclude.isHidden());
            assert!(all.isHidden() && policy.isHidden() && filters.isHidden());
            assert_eq!(include.stringValue().to_string(), "*.png");
            let saved = validated(root, "Saved filter", &[true, true]);
            assert!(!saved.isHidden());
            saved.selectItemAtIndex(1);
            drive::send(&saved);
            assert!(shell.drain_commands().contains(&Command::ExtractionForm {
                serial: 12,
                action: ExtractionFormAction::FilterChoice(1),
            }));
            show(shell, Some(1), true);
            assert!(!include.isEnabled() && !exclude.isEnabled());
            assert_eq!(exclude.stringValue().to_string(), "");
            show(shell, Some(0), true);
            assert!(include.isEnabled() && exclude.isEnabled());
            assert_eq!(exclude.stringValue().to_string(), "First light.png");
            drive::send(&button("Apply"));
            assert!(shell.drain_commands().contains(&Command::ExtractionForm {
                serial: 12,
                action: ExtractionFormAction::ApplyFilter,
            }));
            show(shell, None, false);
            assert!(filters.isHidden());
            assert!(include.isHidden() && exclude.isHidden() && saved.isHidden());
            assert!(!all.isHidden() && !policy.isHidden());
            update(shell, None, true, true, None, None);
            let controls = [
                "Limits",
                "Edit Filters…",
                "Remove Filter",
                "After Extraction…",
            ]
            .map(button);
            for pair in controls.windows(2) {
                let left = pair[0].frame();
                let right = pair[1].frame();
                assert!(left.origin.x + left.size.width <= right.origin.x);
            }
            drive::send(&controls[3]);
            assert!(shell.drain_commands().contains(&Command::ExtractionForm {
                serial: 12,
                action: ExtractionFormAction::EditAfter,
            }));
            let actions = |programs| {
                Some(arcforge_platform_macos::ExtractionAfter {
                    reveal: true,
                    notify: false,
                    programs,
                })
            };
            update(shell, None, true, true, actions(Some(true)), None);
            let programs = button("Run approved programs from the preset");
            let reveal = button("Show the extracted files in Finder");
            assert!(saved.isHidden() && all.isHidden() && filters.isHidden());
            drive::send(&reveal);
            assert!(shell.drain_commands().contains(&Command::ExtractionForm {
                serial: 12,
                action: ExtractionFormAction::RevealAfter(true),
            }));
            update(shell, None, true, true, actions(None), None);
            assert!(programs.isHidden() && !reveal.isHidden());
            drive::send(&button("Apply"));
            assert!(shell.drain_commands().contains(&Command::ExtractionForm {
                serial: 12,
                action: ExtractionFormAction::ApplyAfter,
            }));
            update(shell, None, true, true, None, None);
            assert!(!controls[3].isHidden() && reveal.isHidden());
            update(shell, None, true, true, None, Some(3));
            let scope = validated(root, "Scope", &[true, true]);
            assert!(
                !scope.isHidden(),
                "Scope must be available before More Options"
            );
            assert!(policy.isHidden() && !all.isHidden());
            assert_eq!(scope.indexOfSelectedItem(), 1);
            let folder = field("Folder name").frame();
            let below = scope.frame().origin.y + scope.frame().size.height;
            assert!(below <= folder.origin.y);
            assert!(
                scope.frame().origin.y >= filters.frame().origin.y + filters.frame().size.height
            );
            scope.selectItemAtIndex(0);
            drive::send(&scope);
            assert!(shell.drain_commands().contains(&Command::ExtractionForm {
                serial: 12,
                action: ExtractionFormAction::ScopeAll(false),
            }));
            update(shell, Some(0), true, true, None, Some(3));
            assert!(scope.isHidden() && !include.isHidden());
            update(shell, None, true, true, actions(None), Some(3));
            assert!(scope.isHidden() && !reveal.isHidden());
            update(shell, None, true, true, None, Some(0));
            assert!(scope.isHidden() && !all.isHidden());
            shell.update_extraction_form(None);
        },
    );
}

fn conflict(mtm: MainThreadMarker) {
    use arcforge_platform_macos::{
        ExtractionConflictChoice::{KeepBoth, Skip},
        ExtractionConflictForm, ExtractionConflictIntent, ExtractionConflictRow,
        ExtractionConflictRows,
    };
    with_sheet(
        mtm,
        |shell| {
            shell.update_extraction_conflicts(Some(ExtractionConflictForm {
                heading: "Review Conflicts",
                destination: "Documents",
                summary: "1 file",
                notice: "",
                chosen: "",
                action: "Continue",
                can_continue: false,
                bulk: [false; 3],
                rows: ExtractionConflictRows {
                    serial: 17,
                    revision: 1,
                    count: 1,
                    row: Box::new(|index| {
                        (index == 0).then(|| ExtractionConflictRow {
                            path: "Notes.txt".into(),
                            reason: "File exists",
                            allowed: vec![KeepBoth, Skip],
                            choice: None,
                        })
                    }),
                },
            }));
        },
        |shell, root| {
            let action = validated(root, "Action for selection", &[false, true, true]);
            assert_eq!(action.indexOfSelectedItem(), 0);
            action.selectItemAtIndex(1);
            drive::send(&action);
            assert!(
                shell
                    .drain_commands()
                    .contains(&Command::ExtractionConflict {
                        serial: 17,
                        intent: ExtractionConflictIntent::Choose {
                            row: 0,
                            choice: KeepBoth
                        },
                    })
            );
            shell.update_extraction_conflicts(None);
        },
    );
}
