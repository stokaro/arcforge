//! Windows with pages of settings.

use std::cell::RefCell;
use std::rc::Rc;

use arcforge_form::{Control, Form, FormEvent, Row, TableButton, TableRow};
use arcforge_platform_macos::FormWindow;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSControl, NSControlStateValueOff, NSControlStateValueOn,
    NSImageView, NSPopUpButton, NSScrollView, NSScroller, NSSearchField, NSSwitch, NSTableView,
    NSTextField, NSView,
};
use objc2_foundation::{NSPoint, NSRange, NSRect, NSSize, NSString};

use super::Test;
use super::drive::{Driven, address, labels, send, wait, window};
use super::forms::{self, AFFECTED, FOLDER, HIDDEN, RESET, SAVE_AS, SUFFIX, THEME, VALUE};

pub(crate) const TESTS: &[Test] = &[
    ("save_and_cancel_edit_a_draft", edit_draft),
    (
        "every_control_sends_its_event_once",
        every_control_sends_its_event_once,
    ),
    (
        "an_update_sends_nothing_and_shows_its_values",
        an_update_sends_nothing,
    ),
    ("a_refused_change_goes_back", a_refused_change_goes_back),
    (
        "a_search_shows_results_and_clearing_it_the_page",
        a_search_shows_results,
    ),
    (
        "the_subtitle_stays_on_every_page",
        the_subtitle_stays_on_every_page,
    ),
    ("results_are_live_settings", results_are_live_settings),
    (
        "return_reveals_a_setting_without_changing_it",
        reveal_setting,
    ),
    ("arrow_keys_follow_available_settings", available_settings),
    ("page_symbols_are_not_spoken", page_symbols_are_not_spoken),
    (
        "a_pop_up_says_when_nothing_is_chosen",
        a_pop_up_says_when_nothing_is_chosen,
    ),
    ("same_page_matches_have_distinct_cues", setting_cues),
    ("a_page_in_the_list_opens_it", a_page_in_the_list_opens_it),
    (
        "an_update_keeps_an_unfinished_edit",
        an_update_keeps_an_unfinished_edit,
    ),
    (
        "a_rebuilt_page_keeps_an_unfinished_edit",
        a_rebuilt_page_keeps_an_unfinished_edit,
    ),
    (
        "a_live_text_counts_while_it_is_typed",
        a_live_text_counts_while_it_is_typed,
    ),
    (
        "an_input_method_is_not_interrupted",
        an_input_method_is_not_interrupted,
    ),
    (
        "an_edit_is_reported_before_what_depends_on_it",
        an_edit_is_reported_first,
    ),
    (
        "escape_takes_an_edit_back_then_closes",
        escape_takes_an_edit_back_then_closes,
    ),
    (
        "an_update_keeps_the_scroll_position",
        an_update_keeps_the_scroll_position,
    ),
    (
        "an_answer_may_update_the_window",
        an_answer_may_update_the_window,
    ),
    (
        "an_answer_may_drop_the_window",
        an_answer_may_drop_the_window,
    ),
    (
        "closed_is_for_the_user_and_comes_once",
        closed_is_for_the_user_and_comes_once,
    ),
    ("command_f_and_command_w", command_f_and_command_w),
    (
        "controls_have_names_for_voiceover",
        controls_have_names_for_voiceover,
    ),
    (
        "nothing_overlaps_or_is_cut_off",
        nothing_overlaps_or_is_cut_off,
    ),
    (
        "a_short_list_leaves_room_for_the_last",
        a_short_list_leaves_room_for_the_last,
    ),
    (
        "a_page_with_long_notes_fits_its_window",
        a_page_with_long_notes_fits_its_window,
    ),
    ("tab_reaches_every_control", tab_reaches_every_control),
    ("tab_passes_the_scroll_bars", tab_passes_the_scroll_bars),
    (
        "a_window_needs_the_main_thread",
        a_window_needs_the_main_thread,
    ),
    ("the_window_follows_its_owner", the_window_follows_its_owner),
    (
        "a_form_of_another_kind_replaces_the_window",
        a_form_of_another_kind,
    ),
];

fn change(form: &mut Form, key: u16, with: impl FnOnce(&mut Row)) {
    let row = form
        .pages
        .iter_mut()
        .flat_map(|page| &mut page.rows)
        .find(|row| row.key == key)
        .expect("the row");
    with(row);
}

fn name(key: u16) -> String {
    format!("row.{key}")
}

fn titles(driven: &Driven) -> Vec<String> {
    labels(&driven.window.contentView().unwrap())
}

fn every_control_sends_its_event_once(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    let switch = driven.view::<NSSwitch>(&name(HIDDEN));
    assert_eq!(switch.state(), NSControlStateValueOn);
    driven.click_control(HIDDEN);
    assert_eq!(
        driven.events(),
        [FormEvent::Toggle {
            row: HIDDEN,
            on: false
        }]
    );

    let menu = driven.view::<NSPopUpButton>(&name(THEME));
    menu.selectItemAtIndex(2);
    send(&menu);
    let chosen = FormEvent::Choose {
        row: THEME,
        option: 2,
    };
    assert_eq!(driven.events(), [chosen]);

    driven.click(&name(RESET));
    assert_eq!(driven.events(), [FormEvent::Press { row: RESET }]);

    driven.focus(&name(FOLDER));
    driven.type_text("Archives");
    assert_eq!(driven.events(), [], "the edit has not ended");
    driven.window.makeFirstResponder(None);
    let edit = FormEvent::Edit {
        row: FOLDER,
        text: "Archives".into(),
    };
    assert_eq!(driven.events(), [edit]);

    driven.focus(&name(FOLDER));
    driven.window.makeFirstResponder(None);
    assert_eq!(driven.events(), [], "the text did not change");

    menu.selectItemAtIndex(0);
    send(&menu);
    assert_eq!(driven.events(), [], "the form has this option already");
}

impl Driven {
    fn click_control(&self, key: u16) {
        // SAFETY: nil is a valid sender.
        unsafe { self.view::<NSControl>(&name(key)).performClick(None) };
    }
}

fn an_update_sends_nothing(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    let before = driven.find(&name(THEME)).unwrap();
    let mut form = forms::settings();
    change(&mut form, HIDDEN, |row| {
        row.control = Control::Toggle(false)
    });
    change(&mut form, THEME, |row| {
        row.control = Control::Choice {
            options: vec!["One".into(), "Two".into(), "Two".into()],
            selected: 2,
        };
    });
    change(&mut form, SUFFIX, |row| {
        row.control = Control::Text {
            value: " (2)".into(),
            hint: String::new(),
            live: false,
        };
    });
    change(&mut form, RESET, |row| {
        row.enabled = false;
        row.control = Control::Button {
            title: "Reset".into(),
        };
    });
    driven.update(form);
    wait();
    assert_eq!(driven.events(), []);
    assert_eq!(
        driven.view::<NSSwitch>(&name(HIDDEN)).state(),
        NSControlStateValueOff
    );
    let menu = driven.view::<NSPopUpButton>(&name(THEME));
    assert_eq!(menu.numberOfItems(), 3, "two options may have one title");
    assert_eq!(menu.indexOfSelectedItem(), 2);
    assert_eq!(driven.value(&name(SUFFIX)), " (2)");
    let reset = driven.view::<objc2_app_kit::NSButton>(&name(RESET));
    assert!(!reset.isEnabled());
    assert_eq!(reset.title().to_string(), "Reset");
    assert_eq!(address(&before), address(&menu), "the same control stays");
}

fn a_refused_change_goes_back(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    driven.click_control(HIDDEN);
    driven.update(forms::settings());
    let switch = driven.view::<NSSwitch>(&name(HIDDEN));
    assert_eq!(switch.state(), NSControlStateValueOn);

    driven.focus(&name(SUFFIX));
    driven.command(sel!(selectAll:));
    driven.type_text("/");
    driven.window.makeFirstResponder(None);
    assert_eq!(driven.events().len(), 2);
    driven.update(forms::settings());
    assert_eq!(driven.value(&name(SUFFIX)), " copy");
    assert_eq!(driven.events(), []);
}

/// The page is the title, so the name of what it changes is below it (#796).
fn the_subtitle_stays_on_every_page(_: MainThreadMarker) {
    let mut form = forms::settings();
    form.subtitle = "Notes for the Server".into();
    let driven = Driven::new(form.clone());
    let shown = || {
        let window = &driven.window;
        [window.title(), window.subtitle()].map(|text| text.to_string())
    };
    assert_eq!(shown(), ["General", "Notes for the Server"]);
    form.page = 1;
    form.subtitle = "Notes".into();
    driven.update(form);
    assert_eq!(shown(), ["Extracting", "Notes"]);
}

fn a_search_shows_results(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    assert_eq!(driven.window.title().to_string(), "General");
    assert_eq!(driven.window.subtitle().to_string(), "");
    let pages = driven.view::<NSTableView>("pages");
    assert_eq!(pages.selectedRow(), 0);

    driven.search("files");
    assert_eq!(driven.window.title().to_string(), "Search results");
    let shown = titles(&driven);
    for title in ["Show hidden files", "Files with a download mark"] {
        assert!(shown.contains(&title.into()), "{title} in {shown:?}");
    }
    assert!(!shown.contains(&"Name of a copy".into()), "{shown:?}");
    assert_eq!(pages.selectedRow(), -1, "the results are on no page");

    driven.search("no such setting");
    assert!(titles(&driven).contains(&"No setting matches “no such setting”.".into()));

    driven.search("");
    assert_eq!(driven.window.title().to_string(), "General");
    assert_eq!(pages.selectedRow(), 0);
    assert!(titles(&driven).contains(&"Name of a copy".into()));

    driven.search("theme");
    driven.focus("search");
    driven.command(sel!(cancelOperation:));
    assert_eq!(driven.value("search"), "", "Escape clears the search");
    assert_eq!(driven.window.title().to_string(), "General");
    assert_eq!(driven.events(), [], "the workspace does not hear of it");
}

fn reveal_setting(_: MainThreadMarker) {
    let mut form = forms::settings();
    change(&mut form, forms::MARKS, |row| {
        row.keywords = &["quarantine"]
    });
    let driven = Driven::new(form.clone());
    driven.focus("search");
    driven.search("quarantine");
    driven.command(sel!(moveDown:));
    assert_eq!(driven.window.title().to_string(), "Extracting");
    assert_eq!(driven.value("search"), "quarantine");
    assert_eq!(driven.view::<NSTableView>("pages").selectedRow(), 1);
    assert!(
        driven
            .view::<NSSearchField>("search")
            .currentEditor()
            .is_some()
    );
    assert_eq!(driven.events(), []);
    driven.command(sel!(cancelOperation:));
    assert_eq!(driven.window.title().to_string(), "General");
    assert_eq!(driven.view::<NSTableView>("pages").selectedRow(), 0);
    assert_eq!(driven.events(), []);
    driven.focus("search");
    driven.search("quarantine");
    driven.command(sel!(insertNewline:));
    assert_eq!(driven.window.title().to_string(), "Extracting");
    assert_eq!(driven.value("search"), "");
    assert_eq!(driven.events(), [FormEvent::Page(1)]);
    form.page = 1;
    driven.update(form);
    let mark = driven.view::<NSSwitch>(&name(forms::MARKS));
    assert_eq!(
        address(&driven.window.firstResponder().unwrap()),
        address(&mark)
    );
    assert_eq!(mark.state(), NSControlStateValueOn);
    assert_eq!(driven.events(), []);
    assert!(driven.shortcut("f"));
    driven.search("no such setting");
    driven.command(sel!(insertNewline:));
    assert_eq!(driven.value("search"), "no such setting");
    assert_eq!(driven.events(), []);
}

fn setting_cues(_: MainThreadMarker) {
    let mut form = forms::settings();
    form.subtitle = "Your preferences".into();
    for key in [HIDDEN, FOLDER] {
        change(&mut form, key, |row| row.keywords = &["related"]);
    }
    let driven = Driven::new(form);
    driven.focus("search");
    driven.search("related");
    driven.command(sel!(moveDown:));
    assert_eq!(driven.window.subtitle().to_string(), "Show hidden files");
    driven.command(sel!(moveDown:));
    assert_eq!(driven.window.subtitle().to_string(), "Save in");
    driven.command(sel!(cancelOperation:));
    assert_eq!(driven.window.subtitle().to_string(), "Your preferences");
    assert_eq!(driven.events(), []);
}

fn available_settings(_: MainThreadMarker) {
    let mut form = forms::settings();
    for key in [HIDDEN, forms::MARKS, 11] {
        change(&mut form, key, |row| row.keywords = &["related"]);
    }
    let driven = Driven::new(form.clone());
    driven.focus("search");
    driven.search("related");
    driven.command(sel!(moveUp:));
    assert_eq!(driven.window.title().to_string(), "Extracting");
    driven.command(sel!(moveDown:));
    assert_eq!(driven.window.title().to_string(), "General");
    driven.command(sel!(moveDown:));
    assert_eq!(driven.window.title().to_string(), "Extracting");
    driven.update(form.clone());
    assert_eq!(driven.window.title().to_string(), "Extracting");
    change(&mut form, forms::MARKS, |row| row.enabled = false);
    driven.update(form);
    assert_eq!(driven.window.title().to_string(), "Search results");
    driven.command(sel!(moveUp:));
    driven.command(sel!(insertNewline:));
    assert_eq!(driven.window.title().to_string(), "General");
    assert_eq!(driven.value("search"), "");
    assert_eq!(
        address(&driven.window.firstResponder().unwrap()),
        address(&driven.view::<NSSwitch>(&name(HIDDEN)))
    );
    assert_eq!(driven.events(), [], "same page, no toggles");
}

fn results_are_live_settings(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    driven.search("hidden");
    driven.click_control(HIDDEN);
    let event = FormEvent::Toggle {
        row: HIDDEN,
        on: false,
    };
    assert_eq!(driven.events(), [event]);
    let mut form = forms::settings();
    change(&mut form, HIDDEN, |row| {
        row.control = Control::Toggle(false)
    });
    // The workspace may go to another page meanwhile.
    form.page = 1;
    driven.update(form);
    assert_eq!(driven.value("search"), "hidden");
    let switch = driven.view::<NSSwitch>(&name(HIDDEN));
    assert_eq!(switch.state(), NSControlStateValueOff);
    driven.search("");
    assert_eq!(driven.window.title().to_string(), "Extracting");
    assert_eq!(driven.events(), []);
}

fn a_page_in_the_list_opens_it(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    let pages = driven.view::<NSTableView>("pages");
    let column = pages.tableColumns().firstObject().expect("one column");
    let room = pages.bounds().size.width - column.width();
    assert!(room < 40.0, "the titles have the width of the list");
    driven.select("pages", 1);
    assert_eq!(driven.window.title().to_string(), "Extracting");
    assert_eq!(driven.events(), [FormEvent::Page(1)]);
    let mut form = forms::settings();
    form.page = 1;
    driven.update(form);
    assert_eq!(driven.events(), []);

    driven.search("theme");
    driven.select("pages", 1);
    assert_eq!(driven.value("search"), "", "the page replaces the results");
    assert_eq!(driven.window.title().to_string(), "Extracting");
    assert_eq!(driven.events(), [], "this page is the form's page");
    driven.search("theme");
    driven.select("pages", 3);
    assert_eq!(driven.events(), [FormEvent::Page(3)]);

    driven.update(forms::settings());
    assert_eq!(driven.view::<NSTableView>("pages").selectedRow(), 0);
    assert_eq!(driven.window.title().to_string(), "General");
    assert_eq!(driven.events(), []);
}

fn an_update_keeps_an_unfinished_edit(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    driven.focus(&name(FOLDER));
    driven.type_text("Archives");
    driven.editor().setSelectedRange(NSRange::new(3, 2));
    let mut form = forms::settings();
    change(&mut form, HIDDEN, |row| {
        row.control = Control::Toggle(false)
    });
    change(&mut form, FOLDER, |row| {
        row.control = Control::Text {
            value: "Desktop".into(),
            hint: "Same folder as the files".into(),
            live: false,
        };
    });
    driven.update(form);
    assert_eq!(driven.value(&name(FOLDER)), "Archives");
    assert_eq!(driven.editor().selectedRange(), NSRange::new(3, 2));
    assert_eq!(driven.events(), []);
    driven.window.makeFirstResponder(None);
    let edit = FormEvent::Edit {
        row: FOLDER,
        text: "Archives".into(),
    };
    assert_eq!(driven.events(), [edit]);
}

fn a_rebuilt_page_keeps_an_unfinished_edit(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    driven.focus(&name(FOLDER));
    driven.type_text("Archives");
    driven.editor().setSelectedRange(NSRange::new(8, 0));
    let mut form = forms::settings();
    form.pages[0].rows.insert(
        1,
        forms::row(99, "A new setting", "", Control::Toggle(false)),
    );
    driven.update(form);
    assert!(driven.find(&name(99)).is_some());
    assert_eq!(driven.value(&name(FOLDER)), "Archives");
    driven.type_text("!");
    assert_eq!(driven.events(), []);
    driven.window.makeFirstResponder(None);
    let edit = FormEvent::Edit {
        row: FOLDER,
        text: "Archives!".into(),
    };
    assert_eq!(driven.events(), [edit]);

    // The workspace goes to another page. The edit is not lost, and it does
    // not arrive inside `update`.
    driven.focus(&name(SUFFIX));
    driven.command(sel!(selectAll:));
    driven.type_text("-2");
    assert_eq!(driven.value(&name(SUFFIX)), "-2");
    let mut form = forms::settings();
    form.page = 1;
    driven.update(form);
    assert_eq!(driven.events(), []);
    let edit = FormEvent::Edit {
        row: SUFFIX,
        text: "-2".into(),
    };
    assert_eq!(driven.deferred_events(), [edit]);
    wait();
    assert_eq!(driven.events(), [], "the edit was delivered only once");
}

/// Select by Filter with `value` in its rule.
fn rule(value: &str) -> Form {
    let mut form = forms::rules();
    change(&mut form, VALUE, |row| {
        if let Control::Text { value: shown, .. } = &mut row.control {
            *shown = value.into();
        }
    });
    form
}

fn edit(row: u16, text: &str) -> FormEvent {
    FormEvent::Edit {
        row,
        text: text.into(),
    }
}

/// A text that counts while it is typed (#788). An answer from before the
/// last letter never takes that letter back.
fn a_live_text_counts_while_it_is_typed(_: MainThreadMarker) {
    let driven = Driven::new(rule(""));
    let field = name(VALUE);
    let state = || (driven.value(&field), driven.editor().selectedRange());
    let at = |text: &str, caret: usize| (String::from(text), NSRange::new(caret, 0));
    driven.focus(&field);
    for (typed, text) in [("a", "a"), ("b", "ab"), ("", "a"), ("c", "ac")] {
        if typed.is_empty() {
            driven.command(sel!(deleteBackward:));
        } else {
            driven.type_text(typed);
        }
        assert_eq!(driven.events(), [edit(VALUE, text)]);
    }
    for (edits, text) in [(0, ""), (1, "a"), (2, "ab"), (3, "a"), (4, "ac")] {
        driven.answer(rule(text), edits);
        assert_eq!(state(), at("ac", 2), "the answer to text {edits}");
    }

    // The caret stays in the middle, also when the page gets new views.
    let before = driven.find(&field).unwrap();
    driven.editor().setSelectedRange(NSRange::new(1, 0));
    driven.type_text("b");
    assert_eq!(driven.events(), [edit(VALUE, "abc")]);
    let without_parts = |value: &str| {
        let mut form = rule(value);
        forms::table(&mut form, AFFECTED).filters.clear();
        form
    };
    driven.update(without_parts("abc"));
    let after = driven.find(&field).unwrap();
    assert_ne!(address(&before), address(&after), "the page has new views");
    assert_eq!(state(), at("abc", 2));
    // So it does when the answer is older than the last letter.
    driven.type_text("!");
    assert_eq!(driven.events(), [edit(VALUE, "ab!c")]);
    driven.answer(rule("abc"), 5);
    assert_eq!(state(), at("ab!c", 3));
    driven.update(rule("ab!c"));
    assert_eq!(state(), at("ab!c", 3));

    // Return and leaving the field report nothing that is known already.
    driven.command(sel!(insertNewline:));
    driven.window.makeFirstResponder(None);
    wait();
    assert_eq!(driven.events(), []);
    assert_eq!(driven.value(&field), "ab!c");
    // Leaving the field before the last answer does not bring an older text.
    driven.focus(&field);
    driven.command(sel!(selectAll:));
    driven.type_text("x");
    driven.window.makeFirstResponder(None);
    assert_eq!(driven.value(&field), "x");
    assert_eq!(driven.events(), [edit(VALUE, "x")]);
    // The workspace may show another rule here, also while the user is in
    // the field: a click on a button leaves the keyboard there.
    driven.focus(&field);
    driven.update(rule("*.jpg"));
    assert_eq!(driven.value(&field), "*.jpg");

    // The name of a saved filter counts when it is complete.
    driven.focus(&name(SAVE_AS));
    driven.type_text("Raw");
    assert_eq!(driven.events(), []);
    driven.command(sel!(insertNewline:));
    assert_eq!(driven.events(), [edit(SAVE_AS, "Raw")]);
}

/// Unfinished text of an input method stays as it is until the user confirms
/// it, whatever the answers are.
fn an_input_method_is_not_interrupted(_: MainThreadMarker) {
    let driven = Driven::new(rule(""));
    let field = name(VALUE);
    driven.focus(&field);
    let before = driven.find(&field).unwrap();
    for text in ["k", "か", "かい"] {
        driven.compose(text);
        assert!(driven.composes());
        // In place, with the text of the last answer and with an older one.
        let edits = driven.edits.get();
        driven.answer(rule(""), edits.saturating_sub(1));
        let known = match driven.events().pop() {
            Some(FormEvent::Edit { text, .. }) => text,
            _ => String::new(),
        };
        driven.answer(rule(&known), edits);
        assert!(driven.composes(), "{text} was ended");
        assert_eq!(driven.value(&field), text);
    }
    // The page needs new views, and gets them when the text is confirmed.
    let mut form = rule("かい");
    forms::table(&mut form, AFFECTED).filters.clear();
    driven.update(form.clone());
    wait();
    assert!(driven.composes());
    assert_eq!(address(&before), address(&driven.find(&field).unwrap()));
    driven.type_text("貝");
    assert!(!driven.composes());
    assert_eq!(driven.value(&field), "貝");
    assert_eq!(driven.events(), [edit(VALUE, "貝")]);
    wait();
    assert_ne!(address(&before), address(&driven.find(&field).unwrap()));
    assert_eq!(driven.value(&field), "貝");
    assert_eq!(driven.editor().selectedRange(), NSRange::new(1, 0));
    driven.type_text("!");
    assert_eq!(driven.events(), [edit(VALUE, "貝!")]);
}

fn edit_draft(_: MainThreadMarker) {
    let mut form = forms::settings();
    form.editor = Some(arcforge_form::Editor {
        can_save: true,
        status: "Changes apply when you save this preset.".into(),
    });
    let driven = Driven::new(form.clone());
    assert!(driven.find("search").is_some());
    let save = driven.view::<objc2_app_kit::NSButton>("finish");
    assert_eq!(save.title().to_string(), "Save");
    driven.focus(&name(FOLDER));
    driven.type_text("New");
    driven.click("finish");
    assert_eq!(
        driven.events(),
        [
            FormEvent::Edit {
                row: FOLDER,
                text: "New".into()
            },
            FormEvent::Finish,
        ]
    );
    form.editor.as_mut().unwrap().can_save = false;
    driven.update(form.clone());
    assert!(!save.isEnabled());
    driven.click("cancel");
    assert_eq!(driven.events(), [FormEvent::Closed]);
    nothing_overlaps_in(form);
}

fn an_edit_is_reported_first(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    driven.focus(&name(FOLDER));
    driven.type_text("A");
    driven.click(&name(RESET));
    let edit = FormEvent::Edit {
        row: FOLDER,
        text: "A".into(),
    };
    assert_eq!(driven.events(), [edit, FormEvent::Press { row: RESET }]);
    driven.window.makeFirstResponder(None);
    assert_eq!(driven.events(), [], "not again when the field is left");
}

fn escape_takes_an_edit_back_then_closes(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    driven.focus(&name(SUFFIX));
    driven.type_text("x");
    driven.command(sel!(cancelOperation:));
    assert_eq!(driven.value(&name(SUFFIX)), " copy");
    assert_eq!(driven.events(), []);
    driven.command(sel!(cancelOperation:));
    assert_eq!(driven.events(), [FormEvent::Closed]);

    let driven = Driven::new(forms::settings());
    driven.focus("pages");
    driven.search("theme");
    driven.key("\u{1b}", 53);
    assert_eq!(driven.value("search"), "");
    assert_eq!(driven.events(), []);
    driven.key("\u{1b}", 53);
    assert_eq!(driven.events(), [FormEvent::Closed]);
}

fn an_update_keeps_the_scroll_position(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    driven.window.setContentSize(NSSize::new(740.0, 360.0));
    driven.window.layoutIfNeeded();
    let scroll = driven
        .find(&name(HIDDEN))
        .and_then(|view| view.enclosingScrollView())
        .expect("the page scrolls");
    let clip = scroll.contentView();
    let there = NSPoint::new(0.0, 40.0);
    clip.scrollToPoint(there);
    scroll.reflectScrolledClipView(&clip);
    assert_eq!(clip.bounds().origin, there);

    let mut form = forms::settings();
    change(&mut form, HIDDEN, |row| {
        row.control = Control::Toggle(false)
    });
    driven.update(form.clone());
    driven.window.layoutIfNeeded();
    assert_eq!(clip.bounds().origin, there, "other values");
    form.pages[0]
        .rows
        .push(forms::row(99, "A new setting", "", Control::Toggle(false)));
    driven.update(form.clone());
    driven.window.layoutIfNeeded();
    assert_eq!(clip.bounds().origin, there, "another row");
    form.page = 1;
    driven.update(form);
    driven.window.layoutIfNeeded();
    assert_eq!(
        clip.bounds().origin.y,
        -scroll.contentInsets().top,
        "another page starts at its top"
    );
}

fn an_answer_may_update_the_window(_: MainThreadMarker) {
    let driven = Driven::answered(forms::settings(), |window, event| {
        let mut form = forms::settings();
        if let FormEvent::Toggle { on, .. } = event {
            change(&mut form, HIDDEN, |row| row.control = Control::Toggle(*on));
            // The switch that was pressed goes away with its page's views.
            form.pages[0].rows.remove(1);
        }
        if let FormEvent::Page(page) = event {
            form.page = *page;
        }
        window.update(form);
    });
    let state = |driven: &Driven| driven.view::<NSSwitch>(&name(HIDDEN)).state();
    driven.click_control(HIDDEN);
    assert!(driven.find(&name(THEME)).is_none());
    assert_eq!(state(&driven), NSControlStateValueOff);
    driven.click_control(HIDDEN);
    assert_eq!(state(&driven), NSControlStateValueOn);
    assert_eq!(driven.events().len(), 2);
    driven.select("pages", 1);
    assert_eq!(driven.events(), [FormEvent::Page(1)]);
    assert_eq!(driven.window.title().to_string(), "Extracting");
}

fn an_answer_may_drop_the_window(_: MainThreadMarker) {
    let slot: Rc<RefCell<Option<FormWindow>>> = Rc::new(RefCell::new(None));
    let closed = Rc::new(RefCell::new(0));
    let (held, count) = (slot.clone(), closed.clone());
    let form = FormWindow::prepare(None, "", forms::settings(), move |event| {
        *count.borrow_mut() += 1;
        assert!(matches!(event, FormEvent::Press { .. } | FormEvent::Closed));
        let gone = held.borrow_mut().take();
        drop(gone);
    })
    .expect("a form window");
    let button = super::drive::find(&window(&form).contentView().unwrap(), &name(RESET))
        .unwrap()
        .downcast::<NSControl>()
        .unwrap();
    slot.replace(Some(form));
    // SAFETY: nil is a valid sender.
    unsafe { button.performClick(None) };
    assert!(slot.borrow().is_none());
    assert_eq!(*closed.borrow(), 1, "dropping the window is not an event");
    wait();
}

fn closed_is_for_the_user_and_comes_once(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    driven.focus(&name(FOLDER));
    driven.type_text("A");
    driven.window.performClose(None);
    let edit = FormEvent::Edit {
        row: FOLDER,
        text: "A".into(),
    };
    assert_eq!(driven.events(), [edit, FormEvent::Closed]);
    driven.window.close();
    driven.form.close();
    wait();
    assert_eq!(driven.events(), []);

    let driven = Driven::new(forms::settings());
    driven.form.close();
    wait();
    assert_eq!(driven.events(), [], "the workspace closed the window");
}

fn command_f_and_command_w(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    driven.focus("pages");
    assert!(driven.shortcut("f"));
    let search = driven.view::<NSSearchField>("search");
    assert!(
        search.currentEditor().is_some(),
        "the search has the keyboard"
    );
    assert!(!driven.shortcut("k"));
    assert_eq!(driven.events(), []);
    assert!(driven.shortcut("w"));
    assert_eq!(driven.events(), [FormEvent::Closed]);
}

fn controls_have_names_for_voiceover(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    for (key, label) in [
        (THEME, "Appearance"),
        (HIDDEN, "Show hidden files"),
        (FOLDER, "Save in"),
        (RESET, "Reset Settings…"),
        (7, "Save mark, Choose…"),
    ] {
        let view = driven.find(&name(key)).unwrap();
        let spoken = view.accessibilityLabel().map(|label| label.to_string());
        assert_eq!(spoken.as_deref(), Some(label));
    }
    for (identifier, label) in [("search", "Search settings"), ("pages", "Pages")] {
        let view = driven.find(identifier).unwrap();
        let spoken = view.accessibilityLabel().map(|label| label.to_string());
        assert_eq!(spoken.as_deref(), Some(label));
    }
    fn headings(view: &NSView, into: &mut Vec<String>) {
        for view in view.subviews() {
            let role = view.accessibilityRole().map(|role| role.to_string());
            if role.as_deref() == Some("AXHeading") {
                let label = view.downcast_ref::<NSTextField>().unwrap();
                let shown = label.stringValue().to_string();
                // VoiceOver reads the name of a heading, not its text.
                let spoken = view.accessibilityLabel().map(|label| label.to_string());
                assert_eq!(spoken.as_ref(), Some(&shown));
                into.push(shown);
            }
            headings(&view, into);
        }
    }
    let mut found = Vec::new();
    headings(&driven.window.contentView().unwrap(), &mut found);
    assert_eq!(found, ["Window", "New archives", "This Mac"]);

    let mut form = forms::settings();
    form.pages[0].rows[0].label = "Windows".into();
    driven.update(form);
    let mut found = Vec::new();
    headings(&driven.window.contentView().unwrap(), &mut found);
    assert_eq!(found, ["Windows", "New archives", "This Mac"]);
}

fn page_symbols_are_not_spoken(_: MainThreadMarker) {
    fn images(view: &NSView, into: &mut Vec<Retained<NSImageView>>) {
        for view in view.subviews() {
            match view.downcast::<NSImageView>() {
                Ok(image) => into.push(image),
                Err(view) => images(&view, into),
            }
        }
    }
    for form in [forms::settings(), forms::assistant()] {
        let driven = Driven::new(form);
        let mut found = Vec::new();
        images(&driven.find("pages").unwrap(), &mut found);
        assert!(!found.is_empty(), "the pages have symbols");
        // The cell of an image view is its accessibility element.
        for image in found {
            assert!(!image.cell().unwrap().isAccessibilityElement());
        }
    }
}

/// As the folder of a new archive before it has files.
fn a_pop_up_says_when_nothing_is_chosen(_: MainThreadMarker) {
    let choose = |selected| {
        let mut form = forms::settings();
        change(&mut form, THEME, |row| {
            row.control = Control::Choice {
                options: vec!["Light".into(), "Dark".into()],
                selected,
            };
        });
        form
    };
    let driven = Driven::new(choose(usize::MAX));
    let menu = driven.view::<NSPopUpButton>(&name(THEME));
    // What VoiceOver reads, and what is on the button.
    let shown = || {
        let value = menu.cell().unwrap().accessibilityValue();
        let spoken = value
            .and_then(|value| value.downcast::<NSString>().ok())
            .map(|value| value.to_string());
        let title = menu.title().to_string();
        assert_eq!(spoken.as_ref(), Some(&title));
        title
    };
    assert_eq!(menu.indexOfSelectedItem(), -1);
    assert_eq!(shown(), "Not Chosen");
    let titles = || {
        menu.itemArray()
            .iter()
            .map(|item| item.title().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(), ["Light", "Dark"], "it is not in the menu");

    // Either item can be chosen, and a refused choice goes back.
    menu.selectItemAtIndex(0);
    send(&menu);
    assert_eq!(
        driven.events(),
        [FormEvent::Choose {
            row: THEME,
            option: 0
        }]
    );
    driven.update(choose(usize::MAX));
    assert_eq!(menu.indexOfSelectedItem(), -1);
    assert_eq!(shown(), "Not Chosen");

    driven.update(choose(1));
    assert_eq!(shown(), "Dark");
    assert_eq!(titles(), ["Light", "Dark"]);
    driven.update(choose(usize::MAX));
    assert_eq!(shown(), "Not Chosen");
}

/// The place of every text and control on the page, in the page's
/// coordinates.
fn places(page: &NSView, root: &NSView) -> Vec<(String, NSRect)> {
    let mut found = Vec::new();
    for view in root.subviews() {
        let control = view.downcast_ref::<NSControl>().is_some();
        let whole = control || view.downcast_ref::<NSScrollView>().is_some();
        if whole && !view.isHiddenOrHasHiddenAncestor() {
            let place =
                view.convertRect_toView(view.alignmentRectForFrame(view.bounds()), Some(page));
            found.push((format!("{view:?}"), place));
        } else if !whole {
            found.extend(places(page, &view));
        }
    }
    found
}

fn nothing_overlaps_or_is_cut_off(_: MainThreadMarker) {
    let mut form = forms::settings();
    change(&mut form, THEME, |row| {
        row.control = Control::Choice {
            options: vec!["KiB, MiB, GiB (1 KiB is 1,024 bytes)".into()],
            selected: 0,
        };
        row.detail = "How lists, reports and progress write a size.".into();
    });
    change(&mut form, forms::FORMATS, |row| {
        row.detail = "A caption that does not fit beside the filters of the table.".into();
    });
    for form in [form, forms::rules(), forms::sortable()] {
        nothing_overlaps_in(form);
    }
}

pub(crate) fn nothing_overlaps_in(mut form: Form) {
    let driven = Driven::new(form.clone());
    let least = driven.window.contentMinSize();
    for page in 0..form.pages.len() {
        form.page = page;
        driven.update(form.clone());
        for width in [least.width, 800.0, 1_400.0] {
            driven
                .window
                .setContentSize(NSSize::new(width, least.height));
            driven.window.layoutIfNeeded();
            let key = form.pages[page]
                .rows
                .iter()
                .find(|row| !matches!(row.control, Control::Heading))
                .expect("a row with a control")
                .key;
            let document = driven
                .find(&name(key))
                .and_then(|view| view.enclosingScrollView()?.documentView())
                .expect("the page scrolls");
            let all = places(&document, &document);
            assert!(all.len() > 1, "{all:?}");
            for (index, (view, place)) in all.iter().enumerate() {
                assert!(
                    place.origin.x >= 0.0
                        && place.origin.x + place.size.width <= document.bounds().size.width,
                    "{view} is cut off at {width}: {place:?}"
                );
                for (other, its) in &all[index + 1..] {
                    let apart = place.origin.x + place.size.width <= its.origin.x + 0.5
                        || its.origin.x + its.size.width <= place.origin.x + 0.5
                        || place.origin.y + place.size.height <= its.origin.y + 0.5
                        || its.origin.y + its.size.height <= place.origin.y + 0.5;
                    assert!(
                        apart,
                        "page {page} at {width}: {view} {place:?} and {other} {its:?}"
                    );
                }
            }
        }
    }
}

/// The list with few rows leaves its room to the last list of the page, and
/// the window opens large enough for all of it.
fn a_short_list_leaves_room_for_the_last(_: MainThreadMarker) {
    let driven = Driven::new(forms::rules());
    let [short, last] = [forms::RULES, forms::AFFECTED].map(|key| list(&driven, key));
    assert!(short.frame().size.height < last.frame().size.height);
    fits(&driven);
}

/// The page still fits with five rules, all of them in view, and with the
/// longest notes, where the last list gives up some of its height.
fn a_page_with_long_notes_fits_its_window(_: MainThreadMarker) {
    let mut form = forms::rules();
    change(&mut form, forms::SAVE_AS, |row| {
        row.detail = "This name is in use. Choose another one.".into();
    });
    change(&mut form, forms::RULES, |row| {
        let Control::Table(table) = &mut row.control else {
            panic!("the rules are a table")
        };
        let last = table.rows[3].clone();
        table.rows.push(TableRow { key: 5, ..last });
        for (key, title) in [(4, "Start Over"), (5, "Save Changes")] {
            table.buttons.push(TableButton {
                key,
                title: title.into(),
                enabled: true,
            });
        }
    });
    change(&mut form, forms::VALUE, |row| {
        row.detail = "* is any text, ? one character, [a-z] one of a range, {jpg,png} either. A / at the end takes folders only.".into();
    });
    let driven = Driven::new(form);
    let short = list(&driven, forms::RULES);
    let rules = short.documentView().expect("the rules").frame();
    assert!(
        rules.size.height <= short.contentSize().height,
        "five rules take {} of {}",
        rules.size.height,
        short.contentSize().height
    );
    fits(&driven);
}

fn list(driven: &Driven, key: u16) -> Retained<NSScrollView> {
    let table = driven.find(&name(key)).expect("a table");
    table.enclosingScrollView().expect("a list")
}

fn fits(driven: &Driven) {
    let rules = list(driven, forms::RULES);
    let page = rules.enclosingScrollView().expect("the page scrolls");
    let document = page.documentView().expect("a page").frame();
    assert!(
        document.size.height <= page.contentSize().height,
        "the page takes {} of {}",
        document.size.height,
        page.contentSize().height
    );
}

fn tab_reaches_every_control(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    driven.window.recalculateKeyViewLoop();
    let mut reached = Vec::new();
    let start = driven.find("search").unwrap();
    let mut view = start.clone();
    for _ in 0..1_000 {
        let name = view.accessibilityIdentifier().map(|name| name.to_string());
        reached.extend(name.filter(|name| !name.is_empty()));
        // SAFETY: The window retains every view of its loop.
        let next = unsafe { view.nextKeyView() };
        let Some(next) = next else {
            break;
        };
        if address(&next) == address(&start) {
            break;
        }
        view = next;
    }
    reached.retain(|name| name == "search" || name == "pages" || name.starts_with("row."));
    let expected: Vec<String> = ["search".to_owned(), "pages".to_owned()]
        .into_iter()
        .chain([THEME, 6, HIDDEN, FOLDER, SUFFIX, 7, RESET].map(name))
        .collect();
    assert_eq!(reached, expected);
}

/// A scroll bar that the system always shows would be a stop for Tab, and
/// no focus ring says so.
fn tab_passes_the_scroll_bars(_: MainThreadMarker) {
    fn bars(view: &NSView, found: &mut Vec<bool>) {
        if let Some(bar) = view.downcast_ref::<NSScroller>() {
            found.push(bar.acceptsFirstResponder());
        }
        for view in view.subviews() {
            bars(&view, found);
        }
    }
    for form in [forms::settings(), forms::activity(50)] {
        let driven = Driven::new(form);
        let mut found = Vec::new();
        bars(&driven.window.contentView().unwrap(), &mut found);
        assert!(found.len() > 1);
        assert!(found.iter().all(|takes_keyboard| !takes_keyboard));
    }
}

fn a_window_needs_the_main_thread(_: MainThreadMarker) {
    let refused =
        std::thread::spawn(|| FormWindow::prepare(None, "", forms::settings(), |_| {}).err());
    assert!(refused.join().unwrap().is_some());
}

fn the_window_follows_its_owner(mtm: MainThreadMarker) {
    // SAFETY: AppKit exports this name on every supported macOS.
    let dark = unsafe { objc2_app_kit::NSAppearanceNameDarkAqua };
    let owner = super::pictures::owner(mtm, dark);
    let form = FormWindow::prepare(
        Some(super::pictures::handle(&owner)),
        "",
        forms::settings(),
        |_| {},
    )
    .unwrap();
    use objc2_app_kit::NSAppearanceCustomization;
    let window = window(&form);
    assert_eq!(
        window.effectiveAppearance().name().to_string(),
        dark.to_string()
    );
    // An alert finds the window through the handle's view in this list.
    let app = NSApplication::sharedApplication(mtm);
    assert!(
        app.windows()
            .iter()
            .any(|one| address(&one) == address(&window))
    );
}

fn a_form_of_another_kind(_: MainThreadMarker) {
    let driven = Driven::new(forms::settings());
    driven.search("files");
    driven.update(forms::activity(3));
    assert_eq!(driven.window.title().to_string(), "Activity");
    assert!(driven.find("pages").is_none());
    assert_eq!(driven.value("search"), "");
    let table = driven.view::<NSTableView>(&name(forms::ACTIVITY));
    assert_eq!(table.numberOfRows(), 3);
    driven.update(forms::settings());
    assert_eq!(driven.view::<NSTableView>("pages").numberOfRows(), 4);
    assert_eq!(driven.events(), []);
}
