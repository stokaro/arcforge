//! Tables: on a page, as a whole window, and to choose a row from.

use std::sync::atomic::{AtomicIsize, Ordering};

use arcforge_form::{Control, Form, FormEvent};
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSButton, NSControlStateValueOn, NSSegmentedControl,
    NSTableCellView, NSTableView, NSTextField, NSTextView,
};
use objc2_foundation::{NSPoint, NSRange, NSSize, NSString};

use super::Test;
use super::drive::{Driven, address, send, wait};
use super::forms::{self, ACTIVITY, CLEAR, COPY, FORMATS, REVEAL};

pub(crate) const TESTS: &[Test] = &[
    (
        "a_table_checks_selects_filters_and_presses",
        a_table_checks_selects,
    ),
    (
        "a_search_filters_the_rows_of_a_table_window",
        a_search_filters_the_rows,
    ),
    (
        "the_selected_rows_text_comes_with_the_update",
        the_text_comes_with_the_update,
    ),
    (
        "an_update_without_changes_does_not_reload",
        an_update_without_changes,
    ),
    (
        "an_update_keeps_selection_scroll_and_focus",
        an_update_keeps_the_place,
    ),
    (
        "a_growing_report_keeps_the_place_in_it",
        a_growing_report_keeps_the_place,
    ),
    (
        "the_report_ends_with_a_whole_line",
        the_report_ends_with_a_whole_line,
    ),
    (
        "the_default_button_acts_on_the_selected_row",
        the_default_button,
    ),
    (
        "a_double_click_acts_on_its_row",
        a_double_click_acts_on_its_row,
    ),
    ("tab_leaves_the_text_of_a_row", tab_leaves_the_text_of_a_row),
    (
        "a_button_gets_the_keyboard_back_when_enabled_again",
        a_button_gets_the_keyboard_back,
    ),
    ("an_empty_table_says_so", an_empty_table_says_so),
];

const ACTIVITY_TABLE: &str = "row.30";
const FORMATS_TABLE: &str = "row.20";

fn formats() -> arcforge_form::Form {
    let mut form = forms::settings();
    form.page = 2;
    form
}

fn check_box(table: &NSTableView, row: isize) -> Retained<NSButton> {
    table
        .viewAtColumn_row_makeIfNecessary(0, row, true)
        .and_then(|cell| cell.subviews().firstObject())
        .and_then(|view| view.downcast::<NSButton>().ok())
        .expect("a check box")
}

fn cell(table: &NSTableView, column: isize, row: isize) -> Retained<NSTextField> {
    let cell = table
        .viewAtColumn_row_makeIfNecessary(column, row, true)
        .and_then(|view| view.downcast::<NSTableCellView>().ok())
        .expect("a cell");
    // SAFETY: The cell retains the field it names.
    unsafe { cell.textField() }.expect("a text")
}

fn select(item: Option<u32>) -> FormEvent {
    FormEvent::Select {
        row: ACTIVITY,
        item,
    }
}

fn a_table_checks_selects(_: MainThreadMarker) {
    let driven = Driven::new(formats());
    let table = driven.view::<NSTableView>(FORMATS_TABLE);
    assert_eq!(table.numberOfRows(), 8);
    assert_eq!(table.selectedRow(), 2, "the form's selection");
    assert_eq!(cell(&table, 1, 1).stringValue().to_string(), "7-Zip");

    let zip = check_box(&table, 0);
    assert_eq!(zip.state(), NSControlStateValueOn);
    assert_eq!(zip.accessibilityLabel().unwrap().to_string(), "ZIP");
    assert!(!check_box(&table, 5).isEnabled(), "a disabled row");
    // SAFETY: nil is a valid sender.
    unsafe { zip.performClick(None) };
    let check = |item, on| FormEvent::Check {
        row: FORMATS,
        item,
        on,
    };
    assert_eq!(driven.events(), [check(100, false)]);
    driven.form.update(formats());
    assert_eq!(
        check_box(&table, 0).state(),
        NSControlStateValueOn,
        "the workspace refused"
    );

    driven.select(FORMATS_TABLE, 3);
    let event = FormEvent::Select {
        row: FORMATS,
        item: Some(103),
    };
    assert_eq!(driven.events(), [event]);
    driven.focus(FORMATS_TABLE);
    driven.key(" ", 49);
    assert_eq!(driven.events(), [check(103, true)], "the space bar");

    let filter = driven.view::<NSSegmentedControl>(&format!("{FORMATS_TABLE}.filter"));
    filter.setSelectedSegment(1);
    send(&filter);
    let event = FormEvent::Filter {
        row: FORMATS,
        filter: 1,
    };
    assert_eq!(driven.events(), [event]);

    driven.click(&format!("{FORMATS_TABLE}.button.{REVEAL}"));
    let event = FormEvent::TableButton {
        row: FORMATS,
        button: REVEAL,
        item: Some(103),
    };
    assert_eq!(driven.events(), [event]);
    let other = driven.view::<NSButton>(&format!("{FORMATS_TABLE}.button.23"));
    assert!(!other.isEnabled());
}

fn a_search_filters_the_rows(_: MainThreadMarker) {
    let driven = Driven::new(forms::activity(40));
    let table = driven.view::<NSTableView>(ACTIVITY_TABLE);
    driven.select(ACTIVITY_TABLE, 12);
    assert_eq!(driven.events(), [select(Some(1_012))]);
    driven.search("damaged");
    assert_eq!(table.numberOfRows(), 13);
    assert_eq!(
        cell(&table, 2, 1).stringValue().to_string(),
        "Photos from the summer 5.zip"
    );
    assert_eq!(table.selectedRow(), -1);
    assert_eq!(
        driven.events(),
        [select(None)],
        "a button must not act on a row that is hidden"
    );
    driven.select(ACTIVITY_TABLE, 1);
    assert_eq!(driven.events(), [select(Some(1_004))]);

    let mut form = forms::activity(40);
    forms::table(&mut form, ACTIVITY).selected = Some(4);
    driven.form.update(form);
    assert_eq!(
        driven.value("search"),
        "damaged",
        "an update keeps the search"
    );
    assert_eq!(table.numberOfRows(), 13);
    assert_eq!(table.selectedRow(), 1);
    driven.search("");
    assert_eq!(table.numberOfRows(), 40);
    assert_eq!(table.selectedRow(), 4, "the same row stays selected");
    assert_eq!(driven.events(), []);
}

fn the_text_comes_with_the_update(_: MainThreadMarker) {
    let driven = Driven::new(forms::activity(40));
    let detail = driven.view::<NSTextView>(&format!("{ACTIVITY_TABLE}.detail"));
    let with_detail = |row: usize, text: &str| {
        let mut form = forms::activity(40);
        let table = forms::table(&mut form, ACTIVITY);
        table.selected = Some(row);
        table.rows[row].detail = text.into();
        form
    };
    driven.select(ACTIVITY_TABLE, 1);
    assert_eq!(detail.string().to_string(), "");
    driven.form.update(with_detail(1, "The report of 1"));
    assert_eq!(detail.string().to_string(), "The report of 1");
    driven.select(ACTIVITY_TABLE, 2);
    driven.form.update(with_detail(2, "The report of 2"));
    assert_eq!(detail.string().to_string(), "The report of 2");
    driven.form.update(with_detail(3, ""));
    assert_eq!(detail.string().to_string(), "", "a row without a report");
    assert!(!detail.isEditable() && detail.isSelectable());
    assert_eq!(driven.events(), [select(Some(1_001)), select(Some(1_002))]);
}

fn an_update_without_changes(_: MainThreadMarker) {
    let driven = Driven::new(forms::activity(1_000));
    let table = driven.view::<NSTableView>(ACTIVITY_TABLE);
    assert_eq!(table.numberOfRows(), 1_000);
    // A reload asks for the cells again and would write over this mark.
    let marked = cell(&table, 2, 0);
    marked.setStringValue(&NSString::from_str("marked"));
    let started = std::time::Instant::now();
    for _ in 0..20 {
        driven.form.update(forms::activity(1_000));
    }
    println!("    20 updates of 1,000 rows: {:?}", started.elapsed());
    driven.window.layoutIfNeeded();
    wait();
    assert_eq!(cell(&table, 2, 0).stringValue().to_string(), "marked");

    let mut form = forms::activity(1_000);
    forms::table(&mut form, ACTIVITY).rows[1].cells[3] = "Canceled".into();
    driven.form.update(form);
    assert_eq!(cell(&table, 3, 1).stringValue().to_string(), "Canceled");
    assert_eq!(
        cell(&table, 2, 0).stringValue().to_string(),
        "marked",
        "only the row that changed"
    );
    assert_eq!(driven.events(), []);
}

fn an_update_keeps_the_place(_: MainThreadMarker) {
    let mut form = forms::activity(1_000);
    forms::table(&mut form, ACTIVITY).selected = Some(510);
    let driven = Driven::new(form.clone());
    let table = driven.view::<NSTableView>(ACTIVITY_TABLE);
    driven.focus(ACTIVITY_TABLE);
    let scroll = table.enclosingScrollView().unwrap();
    let clip = scroll.contentView();
    let header = scroll.contentInsets().top;
    let there = NSPoint::new(clip.bounds().origin.x, 500.0 * 24.0 + 7.0 - header);
    clip.scrollToPoint(there);
    scroll.reflectScrolledClipView(&clip);

    // A running job changes a row in view.
    forms::table(&mut form, ACTIVITY).rows[505].cells[3] = "42%".into();
    driven.form.update(form.clone());
    assert_eq!(clip.bounds().origin, there);
    assert_eq!(table.selectedRow(), 510);

    // A new job comes at the top: the rows in view stay in view.
    let list = forms::table(&mut form, ACTIVITY);
    let mut new = list.rows[0].clone();
    new.key = 5_000;
    list.rows.insert(0, new);
    list.selected = Some(511);
    driven.form.update(form.clone());
    driven.window.layoutIfNeeded();
    let row_height = table.rectOfRow(1).origin.y - table.rectOfRow(0).origin.y;
    assert_eq!(clip.bounds().origin.y, there.y + row_height);
    assert_eq!(table.selectedRow(), 511);
    let focused = driven.window.firstResponder().unwrap();
    assert_eq!(address(&focused), address(&table));
    assert_eq!(driven.events(), []);

    // At the top of the list the new job is in view.
    let top = clip.constrainBoundsRect(objc2_foundation::NSRect::new(
        NSPoint::new(there.x, -1_000.0),
        clip.bounds().size,
    ));
    clip.scrollToPoint(top.origin);
    let list = forms::table(&mut form, ACTIVITY);
    let mut new = list.rows[0].clone();
    new.key = 5_001;
    list.rows.insert(0, new);
    list.selected = Some(512);
    driven.form.update(form);
    assert_eq!(clip.bounds().origin, top.origin);
}

fn a_growing_report_keeps_the_place(_: MainThreadMarker) {
    for older in [false, true] {
        report_grows(older);
    }
}

/// The Activity window with a report of so many lines.
fn report(lines: usize) -> Form {
    let mut form = forms::activity(3);
    let table = forms::table(&mut form, ACTIVITY);
    table.selected = Some(0);
    table.rows[0].detail = (0..lines).map(|line| format!("File {line}\n")).collect();
    form
}

/// `older`: with TextKit 1, which an Intel process has. It lays text out
/// later than TextKit 2.
fn report_grows(older: bool) {
    let driven = Driven::new(report(1));
    let detail = driven.view::<NSTextView>(&format!("{ACTIVITY_TABLE}.detail"));
    if older {
        // SAFETY: The view keeps its layout manager. To ask for it is what
        // makes the view use TextKit 1.
        assert!(unsafe { detail.layoutManager() }.is_some());
        assert!(detail.textLayoutManager().is_none());
    }
    driven.form.update(report(100));
    detail.setSelectedRange(NSRange::new(5, 10));
    let scroll = detail.enclosingScrollView().unwrap();
    let clip = scroll.contentView();
    clip.scrollToPoint(NSPoint::new(0.0, 300.0));
    scroll.reflectScrolledClipView(&clip);
    driven.form.update(report(120));
    assert_eq!(detail.string().to_string().lines().count(), 120);
    assert_eq!(clip.bounds().origin.y, 300.0, "TextKit 1: {older}");
    assert_eq!(detail.selectedRange(), NSRange::new(5, 10));
}

fn the_report_ends_with_a_whole_line(_: MainThreadMarker) {
    let driven = Driven::new(report(100));
    let detail = driven.view::<NSTextView>(&format!("{ACTIVITY_TABLE}.detail"));
    // The first letters of "File 0" and "File 1".
    let letter = |at| {
        detail
            .accessibilityFrameForRange(NSRange::new(at, 1))
            .origin
            .y
    };
    let line = (letter(0) - letter(7)).abs();
    assert!((10.0..30.0).contains(&line), "{line}");
    let clip = detail.enclosingScrollView().unwrap().contentView();
    let window = driven.window.contentView().unwrap().frame().size;
    for more in [0.0, 7.0, 22.0] {
        let size = NSSize::new(window.width, window.height + more);
        driven.window.setContentSize(size);
        driven.window.layoutIfNeeded();
        let room = clip.bounds().size.height - detail.textContainerInset().height;
        assert!(room >= 2.0 * line, "{room}");
        assert_eq!(room % line, 0.0, "{room} for lines of {line}");
    }
}

fn the_default_button(_: MainThreadMarker) {
    let driven = Driven::new(forms::chooser());
    let table = driven.view::<NSTableView>(ACTIVITY_TABLE);
    let accepted = |item| FormEvent::TableButton {
        row: ACTIVITY,
        button: COPY,
        item: Some(item),
    };
    let button = driven.view::<NSButton>("accept");
    assert_eq!(button.title().to_string(), "Open");
    assert!(driven.window.defaultButtonCell().is_some());
    assert!(
        driven
            .find(&format!("{ACTIVITY_TABLE}.button.{COPY}"))
            .is_none(),
        "one button, not two"
    );
    assert!(
        driven
            .find(&format!("{ACTIVITY_TABLE}.button.{CLEAR}"))
            .is_some()
    );
    driven.click("accept");
    assert_eq!(driven.events(), [accepted(1_000)]);

    // The search field has the keyboard, chooses the first match, and gives
    // the arrow keys and Return to the list.
    let search = driven.view::<objc2_app_kit::NSSearchField>("search");
    assert!(search.currentEditor().is_some());
    driven.search("damaged");
    assert_eq!(driven.events(), [select(Some(1_001))]);
    driven.focus("search");
    driven.command(sel!(moveDown:));
    assert_eq!(driven.events(), [select(Some(1_004))]);
    driven.command(sel!(insertNewline:));
    assert_eq!(driven.events(), [accepted(1_004)]);
    driven.focus(ACTIVITY_TABLE);
    driven.key("\r", 36);
    assert_eq!(driven.events(), [accepted(1_004)]);

    driven.search("nothing");
    assert_eq!(driven.events(), [select(None)]);
    assert_eq!(table.numberOfRows(), 0);
    assert!(!button.isEnabled());
    driven.key("\r", 36);
    assert_eq!(driven.events(), []);
    driven.search("damaged");
    assert!(button.isEnabled(), "before the workspace answers");
}

/// The row that AppKit says was clicked.
static CLICKED: AtomicIsize = AtomicIsize::new(-1);

extern "C-unwind" fn clicked_row(_table: &NSTableView, _selector: Sel) -> isize {
    CLICKED.load(Ordering::Relaxed)
}

fn a_double_click_acts_on_its_row(mtm: MainThreadMarker) {
    let driven = Driven::new(forms::chooser());
    let table = driven.view::<NSTableView>(ACTIVITY_TABLE);
    // AppKit follows no clicks in a window that is not on screen. Answer
    // for it where the click was; the rest is the table's own action.
    // SAFETY: The function has the signature of NSTableView's method. The
    // window's table class inherits the method and so has none to replace.
    let added = unsafe {
        objc2::ffi::class_addMethod(
            std::ptr::from_ref(table.class()).cast_mut(),
            sel!(clickedRow),
            std::mem::transmute::<
                extern "C-unwind" fn(&NSTableView, Sel) -> isize,
                objc2::runtime::Imp,
            >(clicked_row),
            c"q@:".as_ptr(),
        )
    };
    assert!(added.as_bool());
    let double_click = || {
        let app = NSApplication::sharedApplication(mtm);
        let action = table.doubleAction().expect("a double action");
        // SAFETY: The table sends its own action to its own target.
        unsafe { app.sendAction_to_from(action, table.target().as_deref(), Some(&table)) };
    };
    driven.select(ACTIVITY_TABLE, 3);
    CLICKED.store(3, Ordering::Relaxed);
    double_click();
    let accepted = FormEvent::TableButton {
        row: ACTIVITY,
        button: COPY,
        item: Some(1_003),
    };
    assert_eq!(driven.events(), [select(Some(1_003)), accepted]);

    // A double click on a column title has no row.
    CLICKED.store(-1, Ordering::Relaxed);
    double_click();
    assert_eq!(driven.events(), []);
}

fn tab_leaves_the_text_of_a_row(_: MainThreadMarker) {
    let driven = Driven::new(forms::activity(3));
    driven.window.recalculateKeyViewLoop();
    driven.focus(&format!("{ACTIVITY_TABLE}.detail"));
    driven.key("\t", 48);
    let focused = driven.window.firstResponder().unwrap();
    let detail = driven.find(&format!("{ACTIVITY_TABLE}.detail")).unwrap();
    assert_ne!(address(&focused), address(&detail));
}

/// AppKit takes the keyboard from a button that is disabled.
fn a_button_gets_the_keyboard_back(_: MainThreadMarker) {
    let form = |enabled: bool| {
        let mut form = forms::activity(3);
        let Control::Table(table) = &mut form.pages[0].rows[0].control else {
            unreachable!("Activity is a table");
        };
        for button in &mut table.buttons {
            button.enabled = enabled;
        }
        form
    };
    let name = format!("{ACTIVITY_TABLE}.button.{CLEAR}");
    let driven = Driven::new(form(true));
    let has_keyboard = || {
        let button = driven.find(&name).unwrap();
        address(&driven.window.firstResponder().unwrap()) == address(&button)
    };
    driven.focus(&name);
    assert!(has_keyboard());
    driven.form.update(form(false));
    assert!(!has_keyboard(), "a disabled button has no keyboard");
    let list = driven.find(ACTIVITY_TABLE).unwrap();
    assert_eq!(
        address(&driven.window.firstResponder().unwrap()),
        address(&list),
        "the list of a disabled button has the keyboard"
    );
    driven.form.update(form(true));
    assert!(has_keyboard(), "the button can be pressed again");

    // The user moved on while the button was disabled.
    driven.form.update(form(false));
    driven.key("\t", 48);
    driven.form.update(form(true));
    assert!(!has_keyboard());
}

fn an_empty_table_says_so(_: MainThreadMarker) {
    let driven = Driven::new(forms::activity(0));
    let says = |text: &str| {
        let content = driven.window.contentView().unwrap();
        super::drive::labels(&content)
            .iter()
            .any(|label| label == text)
    };
    assert!(says("Operations appear here while ArcForge is open."));
    driven.form.update(forms::activity(2));
    assert!(!says("Operations appear here while ArcForge is open."));
    driven.search("nothing");
    assert!(says("No item matches “nothing”."));
    assert_eq!(driven.view::<NSTableView>(ACTIVITY_TABLE).numberOfRows(), 0);
    assert_eq!(driven.events(), []);
}
