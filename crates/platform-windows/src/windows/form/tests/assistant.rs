//! An assistant: steps with their state, a question on each page, and the
//! buttons under them.

use arcforge_form::{
    Assistant, Column, Control as Value, Form, FormEvent, NewPassword, Page, PasswordEntry,
    RadioOption, Row, Secret, Suggestion, Table, TableButton, TableRow,
};
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, EM_GETPASSWORDCHAR, TBM_GETRANGEMAX, TBM_SETPOS,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_CONTROL, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_CLICK, BM_GETCHECK, DM_GETDEFID, WM_HSCROLL, WM_NEXTDLGCTL, WM_SETTEXT, WM_USER,
};

use super::super::session::{ACCEPT, BACK, CLOSE, NEXT, PAGES};
use super::{Shown, enabled, plain, row, send, text, visible, with_key};
use crate::OwnerWindow;

const FILES: u16 = 60;
const PURPOSE: u16 = 61;
const LEVEL: u16 = 62;
const ADVANCED: u16 = 63;
const PASSWORD: u16 = 65;
const NO_NAMES: u16 = 66;
const NAME: u16 = 67;
const REMOVE: u16 = 3;
const SUGGESTED: &str = "six words to write down";

fn radio(options: &[(&str, &str, bool)], selected: usize) -> Value {
    let options = options.iter().map(|(title, detail, enabled)| RadioOption {
        title: (*title).into(),
        detail: (*detail).into(),
        enabled: *enabled,
    });
    Value::Radio {
        options: options.collect(),
        selected: Some(selected),
    }
}

fn step(title: &str, state: &str, question: &str, rows: Vec<Row>) -> Page {
    Page {
        title: title.into(),
        state: state.into(),
        question: question.into(),
        rows,
        ..Page::default()
    }
}

fn files() -> Table {
    let column = |title: &str, width| Column {
        title: title.into(),
        width,
        ..Column::default()
    };
    let button = |key, title: &str| TableButton {
        key,
        title: title.into(),
        enabled: true,
    };
    Table {
        columns: vec![column("Name", 52), column("Size", 18), column("Kind", 30)],
        rows: (0..3)
            .map(|key| TableRow {
                key,
                cells: vec![
                    format!("Photo {key}.jpg"),
                    "2.4 MB".into(),
                    "JPG file".into(),
                ],
                detail: format!("C:\\Users\\ada\\Pictures\\Photo {key}.jpg"),
                enabled: true,
                ..TableRow::default()
            })
            .collect(),
        selected: Some(0),
        filters: ["Chosen", "All contents", "Left out"]
            .map(Into::into)
            .to_vec(),
        buttons: vec![
            button(1, "Add files…"),
            button(2, "Add folders…"),
            button(REMOVE, "Remove"),
        ],
        shows_detail: true,
        short: true,
        delete: Some(REMOVE),
        ..Table::default()
    }
}

/// An assistant with every kind of row that only it has, at `page`.
pub(super) fn on(page: usize) -> Form {
    let note = |warning, way_out: Option<&str>| Value::Note {
        warning,
        button: way_out.map(Into::into),
    };
    let choice = |options: &[&str]| Value::Choice {
        options: options.iter().map(|option| (*option).into()).collect(),
        selected: 0,
    };
    let password = NewPassword {
        field: "Password".into(),
        repeat: "Confirm password".into(),
        reveal: "Show password".into(),
        suggest: "Suggest".into(),
        matching: "The passwords match.".into(),
        differing: "The passwords do not match.".into(),
        button: "Set password…".into(),
        suggestion: Suggestion::new(|| Some(Secret::new(SUGGESTED.into()))),
        entered: Suggestion::default(),
    };
    Form {
        title: "New archive".into(),
        page,
        pages: vec![
            step(
                "Files",
                "3 files, 7.2 MB",
                "What goes into the archive?",
                vec![
                    row(FILES, "Files", "", Value::Table(files())),
                    row(
                        6,
                        "1 item cannot be packed. The rest can.",
                        "",
                        note(true, Some("Show them")),
                    ),
                    row(7, "Leave files out", "", Value::Disclosure(false)),
                ],
            ),
            step(
                "Purpose",
                "ZIP",
                "What is the archive for?",
                vec![row(
                    PURPOSE,
                    "What is the archive for?",
                    "",
                    radio(
                        &[
                            (
                                "Send it to anyone",
                                "ZIP. Every computer and phone opens it.",
                                true,
                            ),
                            (
                                "As small as possible",
                                "7z. Packs tighter than ZIP. Opening it needs ArcForge, 7-Zip or a similar program.",
                                true,
                            ),
                            (
                                "A backup that can be repaired",
                                "This needs RAR, which ArcForge Free does not write.",
                                false,
                            ),
                        ],
                        0,
                    ),
                )],
            ),
            step(
                "Compression",
                "Normal",
                "Fast or small?",
                vec![
                    row(
                        LEVEL,
                        "Compression",
                        "Good for most files.",
                        Value::Scale {
                            stops: (0..10).map(|level| format!("Level {level}")).collect(),
                            selected: 6,
                            ends: ["Faster".into(), "Smaller".into()],
                        },
                    ),
                    row(ADVANCED, "Advanced", "", Value::Disclosure(true)),
                    row(
                        8,
                        "ZIP64",
                        "For files over 4 GB.",
                        choice(&["When it is needed", "Never"]),
                    ),
                ],
            ),
            step(
                "Protection",
                "No password yet",
                "Does it need a password?",
                vec![
                    row(
                        64,
                        "Does it need a password?",
                        "",
                        radio(
                            &[
                                (
                                    "No password",
                                    "Anyone who has the archive can open it.",
                                    true,
                                ),
                                (
                                    "A password for the files",
                                    "The names of the files stay readable.",
                                    true,
                                ),
                            ],
                            1,
                        ),
                    ),
                    row(
                        NO_NAMES,
                        "ZIP cannot hide names. 7z and RAR can.",
                        "",
                        note(false, Some("Use 7z")),
                    ),
                    row(
                        PASSWORD,
                        "Password",
                        "A forgotten password cannot be recovered.",
                        Value::NewPassword(password),
                    ),
                ],
            ),
            step(
                "Parts",
                "Parts of 10 MB",
                "One file, or several parts?",
                vec![
                    row(
                        65,
                        "One file, or several parts?",
                        "",
                        radio(
                            &[
                                ("One file", "The easiest to copy and to open.", true),
                                (
                                    "Several parts",
                                    "For mail, or for a disk that does not take the whole archive.",
                                    true,
                                ),
                            ],
                            1,
                        ),
                    ),
                    row(
                        66,
                        "Size of a part",
                        "All files fit into one part.",
                        choice(&["10 MB (mail)", "Another size"]),
                    ),
                    row(
                        67,
                        "Kind of parts",
                        "The parts that the ZIP format has. WinZip and 7-Zip open them.",
                        choice(&["Split ZIP (.z01, .z02, .zip)", "Numbered files (.zip.001)"]),
                    ),
                    Row::heading("If the archive gets damaged"),
                    row(
                        68,
                        "Only RAR has recovery data.",
                        "",
                        note(false, Some("Use RAR")),
                    ),
                ],
            ),
            step(
                "Save",
                "Desktop",
                "Where does it go?",
                vec![
                    row(
                        NAME,
                        "Name",
                        "",
                        Value::Text {
                            value: "Photos.zip".into(),
                            hint: String::new(),
                            live: false,
                        },
                    ),
                    row(
                        9,
                        "Folder",
                        "C:\\Users\\ada\\Desktop",
                        choice(&["Desktop", "Choose folder…"]),
                    ),
                    row(
                        10,
                        "3 files, 7.2 MB, in “Photos.zip” in Desktop. Normal compression. No password.",
                        "",
                        note(false, None),
                    ),
                ],
            ),
        ],
        assistant: Some(Assistant {
            status: "1 item cannot be packed.".into(),
            back: "Back".into(),
            forward: "Next".into(),
            finish: "Create".into(),
            can_finish: true,
            locked: false,
            enter: None,
            brief: None,
        }),
        ..Form::default()
    }
}

fn press(shown: &Shown, control: OwnerWindow) {
    send(control, BM_CLICK, 0, 0);
    shown.settle();
}

/// The button that Return presses.
fn default(shown: &Shown) -> usize {
    (send(shown.dialog, DM_GETDEFID, 0, 0) & 0xffff) as usize
}

#[test]
fn form_assistant_has_steps_with_their_state() {
    let shown = Shown::new(on(1));
    let shows = |words: &str| {
        let all = super::children(shown.dialog);
        all.into_iter().any(|it| visible(it) && plain(it) == words)
    };
    assert!(shows("What is the archive for?"));
    assert!(shows("1 item cannot be packed."));
    assert!(!visible(shown.item(super::SEARCH)), "steps have no search");
    let list = shown.item(PAGES);
    assert_eq!(super::selected_in(list), Some(1));
    let mut form = on(1);
    form.pages[1].question = "What for?".into();
    form.pages[1].state = "7z".into();
    shown.update(&form);
    assert!(shows("What for?"));
    assert_eq!(
        super::selected_in(list),
        Some(1),
        "a new state keeps the step"
    );
    shown.nothing();
}

#[test]
fn form_assistant_goes_through_its_pages() {
    let shown = Shown::new(on(1));
    assert_eq!(plain(shown.focused()), "Send it to anyone");
    assert_eq!(default(&shown), NEXT, "Return goes on");
    shown.key(VK_RETURN);
    assert_eq!(shown.only(), FormEvent::Page(2));
    drop(shown);
    let shown = Shown::new(on(0));
    assert_eq!(default(&shown), NEXT);
    assert!(!enabled(shown.item(BACK)));
    press(&shown, shown.item(NEXT));
    assert_eq!(shown.only(), FormEvent::Page(1));
    // The page is there before the workspace answers.
    shown.named("Send it to anyone");
    press(&shown, shown.item(BACK));
    assert_eq!(shown.only(), FormEvent::Page(0));

    drop(shown);
    let shown = Shown::new(on(4));
    press(&shown, shown.item(NEXT));
    assert_eq!(shown.only(), FormEvent::Page(5));
    assert_eq!(default(&shown), ACCEPT);
    assert!(!enabled(shown.item(NEXT)));
    assert_eq!(text(shown.focused()), "Photos.zip", "ready to type");
    // Return in the field ends its editing and does the work.
    shown.type_in(shown.focused(), "Beach.zip");
    shown.key(VK_RETURN);
    let edit = FormEvent::Edit {
        row: NAME,
        text: "Beach.zip".into(),
    };
    assert_eq!([shown.next(), shown.only()], [edit, FormEvent::Finish]);
}

/// Return in the name of a preset presses its button.
#[test]
fn form_return_can_press_the_button_of_a_field() {
    let mut form = on(5);
    form.assistant.as_mut().unwrap().enter = Some((NAME, PASSWORD));
    let shown = Shown::new(form);
    let field = shown.named("Name");
    shown.type_in(field, "Mail");
    shown.key(VK_RETURN);
    let edit = FormEvent::Edit {
        row: NAME,
        text: "Mail".into(),
    };
    let press = FormEvent::Press { row: PASSWORD };
    assert_eq!([shown.next(), shown.only()], [edit, press]);
}

/// Everything but Cancel goes off when the work begins. The keyboard is not
/// on Cancel then, where a second Return would end it, and it comes back.
#[test]
fn form_the_keyboard_never_ends_on_cancel() {
    let shown = Shown::new(on(2));
    let at = |id: usize| shown.item(id);
    for start in [at(ACCEPT), at(NEXT), at(PAGES)] {
        send(shown.dialog, WM_NEXTDLGCTL, start as usize, 1);
        assert_eq!(shown.focused(), start);
        let mut works = on(2);
        let assistant = works.assistant.as_mut().unwrap();
        assistant.locked = true;
        assistant.can_finish = false;
        for page in &mut works.pages {
            page.rows.iter_mut().for_each(|row| row.enabled = false);
        }
        shown.update(&works);
        assert_ne!(shown.focused(), at(CLOSE));
        assert_ne!(shown.focused(), 0, "the keys still work");
        shown.key(VK_RETURN);
        shown.nothing();
        shown.update(&on(2));
        assert_eq!(shown.focused(), start, "it comes back");
    }
    // Create goes off alone when something is missing.
    send(shown.dialog, WM_NEXTDLGCTL, at(ACCEPT) as usize, 1);
    let mut form = on(2);
    form.assistant.as_mut().unwrap().can_finish = false;
    shown.update(&form);
    assert_ne!(shown.focused(), at(CLOSE));
}

#[test]
fn form_assistant_creates_from_every_page() {
    let shown = Shown::new(on(2));
    press(&shown, shown.item(ACCEPT));
    assert_eq!(shown.only(), FormEvent::Finish);
    with_key(shown.dialog, VK_CONTROL, || shown.key(VK_RETURN));
    assert_eq!(shown.only(), FormEvent::Finish);
    let mut form = on(2);
    form.assistant.as_mut().unwrap().can_finish = false;
    shown.update(&form);
    assert!(!enabled(shown.item(ACCEPT)));
    with_key(shown.dialog, VK_CONTROL, || shown.key(VK_RETURN));
    shown.nothing();
}

#[test]
fn form_arrows_enter_the_next_enabled_radio_choice_and_report_it_once() {
    let shown = Shown::new(on(1));
    let first = shown.named("Send it to anyone");
    let small = shown.named("As small as possible");
    shown.focus(first);
    for (key, button, option) in [
        (VK_DOWN, small, 1),
        (VK_UP, first, 0),
        // Wrap past the disabled third choice in each direction.
        (VK_LEFT, small, 1),
        (VK_RIGHT, first, 0),
    ] {
        shown.key(key);
        assert_eq!(shown.focused(), button);
        assert_eq!(send(button, BM_GETCHECK, 0, 0), BST_CHECKED as isize);
        assert_eq!(
            shown.only(),
            FormEvent::Choose {
                row: PURPOSE,
                option
            }
        );
    }
}

#[test]
fn form_radio_buttons_report_a_choice_once() {
    let shown = Shown::new(on(1));
    let small = shown.named("As small as possible");
    assert!(!enabled(shown.named("A backup that can be repaired")));
    press(&shown, small);
    let choice = FormEvent::Choose {
        row: PURPOSE,
        option: 1,
    };
    assert_eq!(shown.only(), choice);
    press(&shown, small);
    shown.nothing();
    // The workspace refuses.
    shown.update(&on(1));
    let first = shown.named("Send it to anyone");
    assert_eq!(send(first, BM_GETCHECK, 0, 0), BST_CHECKED as isize);
    assert_eq!(send(small, BM_GETCHECK, 0, 0), 0);
}

#[test]
fn form_slider_reports_its_stop() {
    let shown = Shown::new(on(2));
    let slider = shown.of_class("msctls_trackbar32")[0];
    let at = || send(slider, WM_USER, 0, 0);
    assert_eq!((send(slider, TBM_GETRANGEMAX, 0, 0), at()), (9, 6));
    send(slider, TBM_SETPOS, 1, 9);
    send(shown.pane(), WM_HSCROLL, 0, slider);
    send(shown.pane(), WM_HSCROLL, 0, slider);
    let choice = FormEvent::Choose {
        row: LEVEL,
        option: 9,
    };
    assert_eq!(shown.only(), choice);
    // An older answer does not pull it back.
    shown.update(&on(2));
    let mut form = on(2);
    if let Value::Scale { selected, .. } = &mut form.pages[2].rows[0].control {
        *selected = 9;
    }
    shown.update(&form);
    assert_eq!(at(), 9);
    shown.named("Level 9");
}

#[test]
fn form_disclosure_and_way_out_are_buttons() {
    let shown = Shown::new(on(2));
    press(&shown, shown.named("Advanced"));
    let toggle = FormEvent::Toggle {
        row: ADVANCED,
        on: false,
    };
    assert_eq!(shown.only(), toggle);
    drop(shown);
    let shown = Shown::new(on(3));
    press(&shown, shown.named("Use 7z"));
    assert_eq!(shown.only(), FormEvent::Press { row: NO_NAMES });
}

fn fields(shown: &Shown) -> [OwnerWindow; 2] {
    let edits = shown.of_class("Edit");
    let mut hidden = edits.into_iter().filter(|&edit| visible(edit));
    [hidden.next().unwrap(), hidden.next().unwrap()]
}

fn set(field: OwnerWindow, words: &str) {
    let words: Vec<u16> = words.encode_utf16().chain([0]).collect();
    send(field, WM_SETTEXT, 0, words.as_ptr() as isize);
}

fn entry(entry: PasswordEntry) -> FormEvent {
    FormEvent::Password {
        row: PASSWORD,
        entry,
    }
}

fn same(words: &str) -> FormEvent {
    entry(PasswordEntry::Same(Secret::new(words.into())))
}

#[test]
fn form_password_counts_when_both_fields_are_the_same() {
    let shown = Shown::new(on(3));
    let [first, second] = fields(&shown);
    assert_ne!(send(first, EM_GETPASSWORDCHAR, 0, 0), 0, "it is hidden");
    set(first, "tree frog");
    assert_eq!(shown.next(), entry(PasswordEntry::Differs));
    shown.named("The passwords do not match.");
    set(second, "tree frog");
    assert_eq!(shown.only(), same("tree frog"));
    shown.named("The passwords match.");

    // Another page and back: the fields still have it.
    press(&shown, shown.item(BACK));
    press(&shown, shown.item(NEXT));
    assert_eq!(
        [shown.next(), shown.only()],
        [FormEvent::Page(2), FormEvent::Page(3)]
    );
    assert_eq!(fields(&shown).map(text), ["tree frog", "tree frog"]);
    shown.named("The passwords match.");

    // Without a password on this page the text goes.
    let mut form = on(3);
    form.pages[3].rows.retain(|row| row.key != PASSWORD);
    shown.update(&form);
    shown.update(&on(3));
    assert_eq!(fields(&shown).map(text), ["", ""]);
    shown.nothing();
}

/// Alt and a letter reach the buttons on every page, and no control of a page
/// has the same letter.
#[test]
fn form_back_next_and_create_have_access_keys() {
    let key = |words: &str| {
        let mut letters = words.chars();
        while let Some(letter) = letters.next() {
            match (letter, letters.clone().next()) {
                ('&', Some('&')) => drop(letters.next()),
                ('&', key) => return key.map(|key| key.to_ascii_lowercase()),
                _ => {}
            }
        }
        None
    };
    for page in 0..on(0).pages.len() {
        let shown = Shown::new(on(page));
        let titles = [BACK, NEXT, ACCEPT].map(|id| text(shown.item(id)));
        assert_eq!(titles, ["&Back", "&Next", "&Create"]);
        let controls = super::children(shown.pane()).into_iter();
        let mut used: Vec<_> = controls
            .filter(|&control| visible(control))
            .filter_map(|control| key(&text(control)))
            .chain(['b', 'n', 'c'])
            .collect();
        let all = used.len();
        used.sort_unstable();
        used.dedup();
        assert_eq!(used.len(), all, "page {page}: {used:?}");
    }
}

/// The window closed while the archive was written, and opens again.
#[test]
fn form_a_new_window_has_the_password_that_was_entered() {
    let mut form = on(3);
    for row in &mut form.pages[3].rows {
        if let Value::NewPassword(fields) = &mut row.control {
            fields.entered = Suggestion::new(|| Some(Secret::new("tree frog".into())));
        }
    }
    let shown = Shown::new(form);
    let [first, second] = fields(&shown);
    assert_eq!([text(first), text(second)], ["tree frog", "tree frog"]);
    assert_ne!(send(first, EM_GETPASSWORDCHAR, 0, 0), 0, "it is hidden");
    shown.named("The passwords match.");
    shown.nothing();
}

#[test]
fn form_suggested_password_is_shown() {
    let shown = Shown::new(on(3));
    press(&shown, shown.named("Suggest"));
    assert_eq!(shown.only(), same(SUGGESTED));
    let [first, second] = fields(&shown);
    assert_eq!([text(first), text(second)], [SUGGESTED, SUGGESTED]);
    assert_eq!(send(first, EM_GETPASSWORDCHAR, 0, 0), 0, "it is readable");
    press(&shown, shown.named("Show password"));
    assert_ne!(send(second, EM_GETPASSWORDCHAR, 0, 0), 0);
    shown.nothing();
}

#[test]
fn form_delete_takes_the_selected_file_away() {
    let shown = Shown::new(on(0));
    let list = shown
        .of_class("SysListView32")
        .into_iter()
        .find(|&list| list != shown.item(PAGES))
        .unwrap();
    shown.focus(list);
    shown.key(VK_DELETE);
    let press = FormEvent::TableButton {
        row: FILES,
        button: REMOVE,
        item: Some(0),
    };
    assert_eq!(shown.only(), press);
}

#[test]
fn form_escape_leaves_an_assistant() {
    let shown = Shown::new(on(3));
    assert_eq!(plain(shown.item(CLOSE)), "Cancel");
    shown.key(VK_ESCAPE);
    assert_eq!(shown.only(), FormEvent::Closed);
}

pub(super) fn short_form() -> Form {
    let mut form = on(0);
    form.pages = vec![form.pages.remove(5)];
    let rows = &mut form.pages[0].rows;
    rows.truncate(2);
    rows.insert(
        0,
        row(
            FILES,
            "",
            "",
            Value::Button {
                title: "3 files, 7.2 MB".into(),
            },
        ),
    );
    rows.push(row(
        PURPOSE,
        "What is the archive for?",
        "ZIP. Every computer and phone opens it.",
        Value::Choice {
            options: vec!["Send it to anyone".into(), "As small as possible".into()],
            selected: 0,
        },
    ));
    rows.push(row(PASSWORD, "Password", "", Value::Toggle(false)));
    let assistant = form.assistant.as_mut().unwrap();
    assistant.status.clear();
    assistant.brief = Some(arcforge_form::Brief {
        shown: true,
        focus: NAME,
        notice: "Also set: parts of 25 MB.".into(),
        more: "More options".into(),
        fewer: "Fewer options".into(),
    });
    form
}

#[test]
fn short_form_starts_with_the_name_and_goes_to_the_steps() {
    let short = short_form();
    let shown = Shown::new(short.clone());
    assert!(!visible(shown.item(PAGES)));
    let compact = super::client(shown.dialog);
    assert!(!visible(shown.item(NEXT)));
    assert_eq!(default(&shown), ACCEPT);
    assert_eq!(text(shown.focused()), "Photos.zip");
    assert_eq!(plain(shown.item(BACK)), "More options");
    press(&shown, shown.item(BACK));
    assert_eq!(shown.only(), FormEvent::Detail(true));
    let mut full = on(0);
    full.assistant.as_mut().unwrap().brief = Some(arcforge_form::Brief {
        fewer: "Fewer options".into(),
        ..Default::default()
    });
    shown.update(&full);
    assert!(visible(shown.item(PAGES)));
    let expanded = super::client(shown.dialog);
    assert!(expanded.bottom > compact.bottom);
    assert!(expanded.right >= compact.right);
    press(&shown, shown.item(BACK));
    assert_eq!(shown.only(), FormEvent::Detail(false));
    shown.update(&short);
    super::check_layout(&shown, "back from Files");
    assert!(!visible(shown.item(NEXT)));
    let again = super::client(shown.dialog);
    assert_eq!((again.right, again.bottom), (compact.right, compact.bottom));
    assert_eq!(text(shown.focused()), "Photos.zip");
}

#[test]
fn short_form_reveals_both_protected_edits_without_moving_focus() {
    let mut short = short_form();
    let shown = Shown::new(short.clone());
    let toggle = shown.named("Password");
    shown.focus(toggle);
    press(&shown, toggle);
    assert_eq!(
        shown.only(),
        FormEvent::Toggle {
            row: PASSWORD,
            on: true
        }
    );

    let rows = &mut short.pages[0].rows;
    rows.last_mut().unwrap().control = Value::Toggle(true);
    let mut protection = on(3).pages.remove(3).rows;
    let mut fields = protection.pop().unwrap();
    fields.key = 68;
    rows.push(protection.pop().unwrap());
    rows.push(fields);
    shown.update(&short);
    assert_eq!(shown.focused(), shown.named("Password"));

    let pane = shown.pane();
    let height = super::client(pane).bottom;
    let masked: Vec<_> = shown
        .of_class("Edit")
        .into_iter()
        .filter(|&field| visible(field) && send(field, EM_GETPASSWORDCHAR, 0, 0) != 0)
        .collect();
    assert_eq!(masked.len(), 2);
    for control in masked.into_iter().chain([shown.focused()]) {
        let bounds = super::rect(control, pane);
        assert!(
            bounds.top >= 0 && bounds.bottom <= height,
            "control at {}..{} outside 0..{height}",
            bounds.top,
            bounds.bottom
        );
    }
}
