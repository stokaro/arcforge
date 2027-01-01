//! An assistant: steps with their state, a question on each page, and the
//! buttons under them.

use arcforge_form::{Control, Form, FormEvent, PasswordEntry, Secret, Suggestion};
use arcforge_platform_macos::FormWindow;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSControlStateValueOff, NSControlStateValueOn, NSSecureTextField,
    NSSlider, NSTableView, NSTextField,
};
use objc2_foundation::{NSObject, NSPoint, NSRange, NSSize, NSString};

use super::Test;
use super::drive::{Driven, labels, send, wait, window};
use super::forms::{
    self, ADVANCED, FILES, LEVEL, NAME, NO_NAMES, PASSWORD, PURPOSE, REMOVE, SUGGESTED,
};
use super::pages::nothing_overlaps_in;

pub(crate) const TESTS: &[Test] = &[
    ("a_short_form_starts_on_its_name", short_form),
    (
        "the_short_form_keeps_the_focused_name_visible_after_adding_files",
        visible_name,
    ),
    (
        "a_dismissed_name_question_selects_the_whole_draft",
        name_after_cancel,
    ),
    ("the_batch_check_fits_after_more_options", batch_footer),
    ("an_assistant_has_steps", an_assistant_has_steps),
    ("return_goes_on_and_creates_at_the_end", return_goes_on),
    ("the_steps_and_buttons_open_pages", steps_and_buttons),
    ("create_works_when_the_form_says_so", create_works),
    ("a_choice_of_radio_buttons_is_reported", radio_buttons),
    ("the_slider_reports_its_stop", slider),
    ("a_disclosure_and_a_way_out_are_buttons", way_out),
    ("a_password_counts_when_both_are_the_same", password),
    (
        "a_password_stays_while_another_page_is_shown",
        password_stays,
    ),
    ("a_suggested_password_is_shown", suggestion),
    ("a_new_window_has_the_password_that_was_entered", entered),
    ("nothing_overlaps_in_an_assistant", overlaps),
    ("delete_removes_the_selected_file", delete),
    ("escape_leaves_an_assistant_once", escape),
    ("a_question_keeps_the_assistant_open", question),
    (
        "more_options_leave_the_size_of_the_brief_form",
        more_options_leave_the_size_of_the_brief_form,
    ),
];

fn on(page: usize) -> Form {
    Form {
        page,
        ..forms::assistant()
    }
}

fn name(key: u16) -> String {
    format!("row.{key}")
}

fn button(driven: &Driven, name: &str) -> Retained<NSButton> {
    driven.view(name)
}

/// The two forms share a window, and their title bars differ in height. With
/// one saved frame for both, each More Options made the next window smaller.
fn more_options_leave_the_size_of_the_brief_form(_: MainThreadMarker) {
    const FRAME: &str = "FormWindowFrameTest";
    let forget = || {
        for kind in ["", "Brief", "Steps"] {
            let key = NSString::from_str(&format!("NSWindow Frame {FRAME}{kind}"));
            // SAFETY: Both methods have these signatures.
            unsafe {
                let defaults: Retained<NSObject> =
                    objc2::msg_send![objc2::class!(NSUserDefaults), standardUserDefaults];
                let _: () = objc2::msg_send![&*defaults, removeObjectForKey: &*key];
            }
        }
    };
    let full = on(0);
    let mut brief = on(0);
    brief.pages = vec![brief.pages.remove(4)];
    brief.assistant.as_mut().unwrap().brief = Some(arcforge_form::Brief {
        shown: true,
        focus: NAME,
        more: "More Options".into(),
        fewer: "Fewer Options".into(),
        ..Default::default()
    });
    forget();
    let mut place = 100.0;
    let sizes = [(); 3].map(|()| {
        let form = FormWindow::prepare(None, FRAME, brief.clone(), |_| {}).expect("a form window");
        let window = window(&form);
        let size = window.contentRectForFrameRect(window.frame()).size;
        // The saved frame of the steps has the place of the last window.
        place += 40.0;
        window.setFrameOrigin(NSPoint::new(place, 200.0));
        let before = window.frame();
        form.update(full.clone());
        let after = window.frame();
        assert_eq!(
            (before.mid().x, before.max().y),
            (after.mid().x, after.max().y),
            "the window stays where it is"
        );
        window.setContentSize(NSSize::new(size.width + 100.0, size.height + 50.0));
        form.close();
        (size.width, size.height)
    });
    forget();
    assert_eq!(sizes, [sizes[0]; 3]);
}

fn an_assistant_has_steps(_: MainThreadMarker) {
    let driven = Driven::new(on(1));
    let list = driven.view::<NSTableView>("pages");
    assert_eq!(list.numberOfRows(), 5);
    assert_eq!(list.selectedRow(), 1);
    assert_eq!(
        list.accessibilityLabel().unwrap().to_string(),
        "Steps",
        "a screen reader hears what the list is"
    );
    let shown = labels(&driven.window.contentView().unwrap());
    for text in [
        "3 files, 7.2 MB",
        "No password yet",
        "What is the archive for?",
        "1 item cannot be packed.",
    ] {
        assert!(shown.iter().any(|label| label == text), "{text}: {shown:?}");
    }
    assert!(driven.find("search").is_none(), "steps have no search");

    let mut form = on(1);
    form.pages[1].state = "7z".into();
    driven.update(form);
    driven.window.layoutIfNeeded();
    let shown = labels(&driven.window.contentView().unwrap());
    assert!(shown.iter().any(|label| label == "7z"), "{shown:?}");
}

fn return_goes_on(_: MainThreadMarker) {
    let driven = Driven::new(on(0));
    let key = |name: &str| button(&driven, name).keyEquivalent().to_string();
    assert_eq!(
        (key("forward").as_str(), key("finish").as_str()),
        ("\r", "")
    );
    driven.update(on(4));
    assert_eq!(
        (key("forward").as_str(), key("finish").as_str()),
        ("", "\r")
    );
    assert!(!button(&driven, "forward").isEnabled());
    // Return in the name of a preset presses its button.
    let mut form = on(4);
    form.assistant.as_mut().unwrap().enter = Some((NAME, PASSWORD));
    driven.update(form);
    driven.focus(&name(NAME));
    driven.command(sel!(selectAll:));
    driven.type_text("Mail");
    driven.command(sel!(insertNewline:));
    let edit = FormEvent::Edit {
        row: NAME,
        text: "Mail".into(),
    };
    assert_eq!(driven.events(), [edit, FormEvent::Press { row: PASSWORD }]);
    // Command-Return creates on every page.
    driven.update(on(1));
    assert!(driven.shortcut("\r"));
    assert_eq!(driven.events(), [FormEvent::Finish]);
}

fn steps_and_buttons(_: MainThreadMarker) {
    let driven = Driven::new(on(0));
    assert!(!button(&driven, "back").isEnabled());
    driven.click("forward");
    assert_eq!(driven.events(), [FormEvent::Page(1)]);
    // The page is there before the workspace answers.
    assert!(driven.find(&format!("row.{PURPOSE}.option.0")).is_some());
    driven.click("back");
    driven.select("pages", 4);
    assert_eq!(driven.events(), [FormEvent::Page(0), FormEvent::Page(4)]);
    // The button that goes on puts the keyboard in the first field.
    driven.click("back");
    driven.click("forward");
    assert_eq!(driven.editor().string().to_string(), "Photos.zip");
    driven.events();
}

fn create_works(_: MainThreadMarker) {
    let mut form = on(2);
    let driven = Driven::new(form.clone());
    driven.click("finish");
    assert_eq!(driven.events(), [FormEvent::Finish]);
    form.assistant.as_mut().unwrap().can_finish = false;
    driven.update(form);
    assert!(!button(&driven, "finish").isEnabled());
    assert!(driven.shortcut("\r"), "the key does not go to the menu");
    assert_eq!(driven.events(), []);

    // A name that is being typed counts.
    let driven = Driven::new(on(4));
    driven.focus(&name(NAME));
    driven.type_text("Beach.zip");
    driven.click("finish");
    assert_eq!(
        driven.events(),
        [
            FormEvent::Edit {
                row: NAME,
                text: "Beach.zip".into()
            },
            FormEvent::Finish
        ]
    );
}

fn radio_buttons(_: MainThreadMarker) {
    let driven = Driven::new(on(1));
    let option = |index| button(&driven, &format!("row.{PURPOSE}.option.{index}"));
    assert_eq!(option(0).state(), NSControlStateValueOn);
    assert!(!option(2).isEnabled(), "what is not possible is off");
    driven.click(&format!("row.{PURPOSE}.option.1"));
    assert_eq!(
        driven.events(),
        [FormEvent::Choose {
            row: PURPOSE,
            option: 1
        }]
    );
    assert_eq!(option(0).state(), NSControlStateValueOff);
    // The workspace refuses.
    driven.update(on(1));
    assert_eq!(option(0).state(), NSControlStateValueOn);
    assert_eq!(
        option(1).accessibilityHelp().unwrap().to_string(),
        "7z. Packs tighter than ZIP. Opening it needs ArcForge, 7-Zip or a similar program."
    );
}

fn slider(_: MainThreadMarker) {
    let driven = Driven::new(on(2));
    let slider = driven.view::<NSSlider>(&name(LEVEL));
    assert_eq!(
        (slider.numberOfTickMarks(), slider.doubleValue()),
        (10, 6.0)
    );
    slider.setDoubleValue(9.0);
    send(&slider);
    send(&slider);
    let sent = FormEvent::Choose {
        row: LEVEL,
        option: 9,
    };
    assert_eq!(driven.events(), [sent.clone(), sent], "until the answer");
    let mut form = on(2);
    if let Control::Scale { selected, .. } = &mut form.pages[2].rows[0].control {
        *selected = 9;
    }
    driven.update(form);
    let shown = labels(&driven.window.contentView().unwrap());
    assert!(shown.iter().any(|label| label == "Level 9"), "{shown:?}");
    assert_eq!(driven.events(), []);
}

fn way_out(_: MainThreadMarker) {
    let driven = Driven::new(on(2));
    driven.click(&name(ADVANCED));
    assert_eq!(
        driven.events(),
        [FormEvent::Toggle {
            row: ADVANCED,
            on: false
        }]
    );
    driven.update(on(3));
    driven.click(&name(NO_NAMES));
    assert_eq!(driven.events(), [FormEvent::Press { row: NO_NAMES }]);
}

/// Type `text` into one of the password fields.
fn type_password(driven: &Driven, field: usize, text: &str) {
    let name = format!("row.{PASSWORD}.secure.{field}");
    driven.focus(&name);
    driven.type_text(text);
}

fn entry(entry: PasswordEntry) -> FormEvent {
    FormEvent::Password {
        row: PASSWORD,
        entry,
    }
}

fn same(text: &str) -> FormEvent {
    entry(PasswordEntry::Same(Secret::new(text.into())))
}

fn password(_: MainThreadMarker) {
    let driven = Driven::new(on(3));
    let field = driven.view::<NSSecureTextField>(&format!("row.{PASSWORD}.secure.0"));
    assert_eq!(field.accessibilityLabel().unwrap().to_string(), "Password");
    type_password(&driven, 0, "tree frog");
    assert_eq!(driven.events(), [entry(PasswordEntry::Differs)]);
    type_password(&driven, 1, "tree frog");
    assert_eq!(driven.events(), [same("tree frog")]);
    let shown = labels(&driven.window.contentView().unwrap());
    assert!(shown.iter().any(|label| label == "The passwords match."));
    type_password(&driven, 1, "!");
    assert_eq!(driven.events().last(), Some(&entry(PasswordEntry::Differs)));
}

fn password_stays(_: MainThreadMarker) {
    let driven = Driven::new(on(3));
    type_password(&driven, 0, "tree frog");
    type_password(&driven, 1, "tree frog");
    driven.events();
    driven.click("back");
    driven.click("forward");
    assert_eq!(driven.events(), [FormEvent::Page(2), FormEvent::Page(3)]);
    let typed = |field: usize| driven.value(&format!("row.{PASSWORD}.secure.{field}"));
    assert_eq!([typed(0), typed(1)], ["tree frog", "tree frog"]);

    // Without a password on this page the fields are emptied.
    let mut form = on(3);
    form.pages[3].rows.retain(|row| row.key != PASSWORD);
    driven.update(form);
    driven.update(on(3));
    assert_eq!([typed(0), typed(1)], ["", ""]);
    assert_eq!(driven.events(), []);
}

/// The window closed while the archive was written, and opens again.
fn entered(_: MainThreadMarker) {
    let mut form = on(3);
    for row in &mut form.pages[3].rows {
        if let Control::NewPassword(fields) = &mut row.control {
            fields.entered = Suggestion::new(|| Some(Secret::new("tree frog".into())));
        }
    }
    let driven = Driven::new(form);
    let typed = |field: usize| driven.value(&format!("row.{PASSWORD}.secure.{field}"));
    assert_eq!([typed(0), typed(1)], ["tree frog", "tree frog"]);
    let shown = labels(&driven.window.contentView().unwrap());
    assert!(shown.iter().any(|label| label == "The passwords match."));
    assert_eq!(driven.events(), [], "nobody typed it now");
}

fn suggestion(_: MainThreadMarker) {
    let driven = Driven::new(on(3));
    driven.click(&format!("row.{PASSWORD}.suggest"));
    assert_eq!(driven.events(), [same(SUGGESTED)]);
    let plain = driven.view::<NSTextField>(&format!("row.{PASSWORD}.plain.0"));
    assert!(!plain.isHidden(), "it is there to be written down");
    assert_eq!(plain.stringValue().to_string(), SUGGESTED);
    // Hiding it again keeps it.
    driven.click(&format!("row.{PASSWORD}.reveal"));
    assert!(plain.isHidden());
    assert_eq!(
        plain.stringValue().to_string(),
        "",
        "no readable copy stays"
    );
    let hidden = driven.value(&format!("row.{PASSWORD}.secure.1"));
    assert_eq!(hidden, SUGGESTED);
}

fn overlaps(_: MainThreadMarker) {
    // The views of a radio group count from its own bottom, so the pages
    // are looked at one by one.
    for page in [0, 2, 4] {
        let mut form = forms::assistant();
        form.pages = vec![form.pages[page].clone(), form.pages[page].clone()];
        nothing_overlaps_in(form);
    }
}

fn delete(_: MainThreadMarker) {
    let driven = Driven::new(on(0));
    driven.focus(&name(FILES));
    driven.key("\u{7f}", 51);
    assert_eq!(
        driven.events(),
        [FormEvent::TableButton {
            row: FILES,
            button: REMOVE,
            item: Some(0)
        }]
    );
}

fn escape(_: MainThreadMarker) {
    let driven = Driven::new(on(3));
    driven.focus(&format!("row.{PASSWORD}.secure.0"));
    driven.command(sel!(cancelOperation:));
    wait();
    assert_eq!(driven.events(), [FormEvent::Closed]);
}

fn question(_: MainThreadMarker) {
    let mut form = on(0);
    form.pages = vec![form.pages.remove(4)];
    let assistant = form.assistant.as_mut().unwrap();
    assistant.question = Some((81, 82));
    assistant.brief = Some(arcforge_form::Brief {
        shown: true,
        focus: NAME,
        ..Default::default()
    });
    let driven = Driven::new(form);
    driven.focus(&name(NAME));
    driven.command(sel!(cancelOperation:));
    wait();
    assert_eq!(driven.events(), [FormEvent::Press { row: 82 }]);
    driven.click("cancel");
    assert_eq!(driven.events(), [FormEvent::Press { row: 82 }]);
    driven.click("finish");
    assert_eq!(driven.events(), [FormEvent::Press { row: 81 }]);
    assert!(driven.shortcut("\r"));
    assert_eq!(driven.events(), [FormEvent::Press { row: 81 }]);
    assert!(driven.shortcut("w"));
    assert_eq!(driven.events(), [FormEvent::Press { row: 82 }]);
    assert!(button(&driven, "back").isHidden());
    assert!(button(&driven, "forward").isHidden());
    driven.update(on(4));
    assert!(!button(&driven, "back").isHidden());
    assert!(!button(&driven, "forward").isHidden());
}

fn batch_footer(_: MainThreadMarker) {
    let mut brief = on(0);
    brief.pages = vec![brief.pages.remove(4)];
    brief.assistant.as_mut().unwrap().brief = Some(arcforge_form::Brief {
        shown: true,
        focus: NAME,
        more: "More Options".into(),
        fewer: "Fewer Options".into(),
        ..Default::default()
    });
    for compact in [false, true] {
        let driven = Driven::new(brief.clone());
        if compact {
            driven.window.setContentSize(driven.window.contentMinSize());
        }
        let mut full = on(4);
        let assistant = full.assistant.as_mut().unwrap();
        assistant.status = "Checking the new archive…".into();
        assistant.locked = true;
        assistant.can_finish = false;
        driven.update(full.clone());
        driven.window.layoutIfNeeded();
        let size = driven
            .window
            .contentRectForFrameRect(driven.window.frame())
            .size;
        let minimum = driven.window.contentMinSize();
        assert!(
            size.width >= minimum.width && size.height >= minimum.height,
            "{size:?} below {minimum:?}"
        );
        for width in [size.width, 840.0, 1100.0, minimum.width] {
            driven
                .window
                .setContentSize(NSSize::new(width, size.height));
            driven.window.layoutIfNeeded();
            let note = driven.view::<NSTextField>("status");
            let bounds = note.frame();
            assert!(!note.isHidden());
            assert_eq!(note.stringValue().to_string(), "Checking the new archive…");
            assert!(
                bounds.size.width >= note.intrinsicContentSize().width,
                "clipped at {width}: {bounds:?}"
            );
            let cancel = button(&driven, "cancel").frame();
            let back = button(&driven, "back").frame();
            assert!(cancel.origin.x + cancel.size.width <= back.origin.x);
            assert!(
                bounds.origin.y + bounds.size.height <= cancel.origin.y
                    || (bounds.origin.x >= cancel.origin.x + cancel.size.width
                        && bounds.origin.x + bounds.size.width <= back.origin.x)
            );
        }
        full.assistant.as_mut().unwrap().status.clear();
        driven.update(full);
        driven.window.layoutIfNeeded();
        assert!(
            driven
                .view::<NSTextField>("status")
                .stringValue()
                .is_empty()
        );
    }
}

fn name_after_cancel(_: MainThreadMarker) {
    for short in [false, true] {
        let mut form = on(if short { 0 } else { 4 });
        if short {
            form.pages = vec![form.pages.remove(4)];
        }
        form.assistant.as_mut().unwrap().brief = Some(arcforge_form::Brief {
            shown: short,
            focus: NAME,
            more: "More Options".into(),
            fewer: "Fewer Options".into(),
            ..Default::default()
        });
        let mut waiting = form.clone();
        let controls = waiting.assistant.as_mut().unwrap();
        controls.locked = true;
        controls.status.clear();
        controls.can_finish = false;
        if !short {
            waiting.page = 0;
        }
        for row in &mut waiting.pages[waiting.page].rows {
            row.enabled = false;
        }
        let driven = Driven::new(waiting);
        driven.update(form.clone());
        assert_eq!(driven.editor().string().to_string(), "Photos.zip");
        assert_eq!(driven.editor().selectedRange(), NSRange::new(0, 10));
        driven.editor().setSelectedRange(NSRange::new(2, 0));
        driven.update(form);
        assert_eq!(driven.editor().selectedRange(), NSRange::new(2, 0));
        assert!(driven.events().is_empty());
    }
}

fn visible_name(_: MainThreadMarker) {
    let mut form = on(0);
    let mut files = form.pages[0].rows.clone();
    form.pages = vec![form.pages.remove(4)];
    form.assistant.as_mut().unwrap().brief = Some(arcforge_form::Brief {
        shown: true,
        focus: NAME,
        more: "More Options".into(),
        fewer: "Fewer Options".into(),
        ..Default::default()
    });
    let driven = Driven::new(form.clone());
    driven.window.setContentSize(driven.window.contentMinSize());
    driven.window.layoutIfNeeded();
    driven.editor().setSelectedRange(NSRange::new(1, 3));
    // The chosen files appear above the name after the panel returns.
    files.append(&mut form.pages[0].rows);
    form.pages[0].rows = files;
    driven.update(form);
    driven.window.layoutIfNeeded();
    let field = driven.view::<NSTextField>(&name(NAME));
    assert_eq!(driven.editor().selectedRange(), NSRange::new(1, 3));
    // AppKit can expose the whole clip view in field coordinates.
    let visible = field.visibleRect();
    let size = field.bounds().size;
    assert!(
        visible.origin.x <= 0.0
            && visible.origin.y <= 0.0
            && visible.origin.x + visible.size.width >= size.width
            && visible.origin.y + visible.size.height >= size.height,
        "the name is clipped: {visible:?} for {size:?}"
    );
    assert!(driven.events().is_empty());
}

fn short_form(_: MainThreadMarker) {
    let mut form = on(0);
    form.pages = vec![form.pages.remove(4)];
    let assistant = form.assistant.as_mut().unwrap();
    assistant.brief = Some(arcforge_form::Brief {
        shown: true,
        focus: NAME,
        notice: "Also set: parts of 25 MB.".into(),
        more: "More Options".into(),
        fewer: "Fewer Options".into(),
    });
    let driven = Driven::new(form);
    assert!(driven.find("pages").is_none());
    assert_eq!(button(&driven, "finish").keyEquivalent().to_string(), "\r");
    assert_eq!(button(&driven, "back").title().to_string(), "More Options");
    assert_eq!(driven.editor().string().to_string(), "Photos.zip");
    driven.type_text("New.zip");
    driven.click("back");
    assert_eq!(
        driven.events(),
        [
            FormEvent::Edit {
                row: NAME,
                text: "New.zip".into()
            },
            FormEvent::Detail(true),
        ]
    );
    let mut full = on(0);
    full.assistant.as_mut().unwrap().brief = Some(arcforge_form::Brief {
        fewer: "Fewer Options".into(),
        ..Default::default()
    });
    driven.update(full);
    assert!(driven.find("pages").is_some());
    driven.click("back");
    assert_eq!(driven.events(), [FormEvent::Detail(false)]);
}
