//! The forms of the tests and pictures.

use arcforge_form::{
    Accept, Assistant, Column, Control, Form, NewPassword, Page, RadioOption, Row, Search, Secret,
    Suggestion, Table, TableButton, TableRow,
};

pub(crate) const THEME: u16 = 1;
pub(crate) const HIDDEN: u16 = 2;
pub(crate) const FOLDER: u16 = 3;
pub(crate) const SUFFIX: u16 = 4;
pub(crate) const RESET: u16 = 5;
pub(crate) const MARKS: u16 = 10;
pub(crate) const FORMATS: u16 = 20;
pub(crate) const REVEAL: u16 = 21;
pub(crate) const ACTIVITY: u16 = 30;
pub(crate) const RULES: u16 = 50;
pub(crate) const AFFECTED: u16 = 51;
pub(crate) const SAVE_AS: u16 = 53;
pub(crate) const VALUE: u16 = 55;
pub(crate) const COPY: u16 = 1;
pub(crate) const CLEAR: u16 = 2;

pub(crate) fn row(key: u16, label: &str, detail: &str, control: Control) -> Row {
    Row {
        key,
        label: label.into(),
        detail: detail.into(),
        keywords: &[],
        icon_choices: None,
        enabled: true,
        control,
    }
}

fn choice(options: &[&str], selected: usize) -> Control {
    Control::Choice {
        options: options.iter().map(|option| (*option).into()).collect(),
        selected,
    }
}

fn button(title: &str) -> Control {
    Control::Button {
        title: title.into(),
    }
}

fn value(value: &str, hint: &str) -> Control {
    Control::Text {
        value: value.into(),
        hint: hint.into(),
        live: false,
    }
}

fn columns(columns: &[(&str, u8)]) -> Vec<Column> {
    columns
        .iter()
        .map(|(title, width)| Column {
            title: (*title).into(),
            width: *width,
            ..Column::default()
        })
        .collect()
}

fn buttons(buttons: &[(u16, &str, bool)]) -> Vec<TableButton> {
    buttons
        .iter()
        .map(|(key, title, enabled)| TableButton {
            key: *key,
            title: (*title).into(),
            enabled: *enabled,
        })
        .collect()
}

/// Every kind of control, over four pages.
pub(crate) fn settings() -> Form {
    let mut theme = row(
        THEME,
        "Appearance",
        "",
        choice(&["Match the system", "Light", "Dark"], 0),
    );
    theme.keywords = &["theme", "night"];
    let mut quarantine = row(
        11,
        "Open folders that were extracted",
        "Finder shows the new folder when an extraction ends. A file opens only when the archive held nothing else.",
        Control::Toggle(false),
    );
    quarantine.enabled = false;
    Form {
        title: "ArcForge Settings".into(),
        subtitle: String::new(),
        search_hint: "Search settings".into(),
        page: 0,
        accept: None,
        editor: None,
        assistant: None,
        edits: 0,
        pages: vec![
            Page {
                title: "General".into(),
                symbol: "gearshape",
                rows: vec![
                    Row::heading("Window"),
                    theme,
                    row(
                        6,
                        "File sizes",
                        "Finder counts 1 KB as 1,000 bytes.",
                        choice(&["1 KB is 1,000 bytes", "1 KiB is 1,024 bytes"], 0),
                    ),
                    row(
                        HIDDEN,
                        "Show hidden files",
                        "Lists names that start with a dot in Files and in archives.",
                        Control::Toggle(true),
                    ),
                    Row::heading("New archives"),
                    row(
                        FOLDER,
                        "Save in",
                        "The folder the Save panel opens in. Leave it empty to use the folder of the first file.",
                        value("", "Same folder as the files"),
                    ),
                    row(SUFFIX, "Name of a copy", "", value(" copy", "")),
                    row(7, "Save mark", "", button("Choose…")),
                    Row::heading("This Mac"),
                    row(
                        RESET,
                        "",
                        "Sets every choice back to its first value. Favorites and passwords stay.",
                        button("Reset Settings…"),
                    ),
                ],
                ..Page::default()
            },
            Page {
                title: "Extracting".into(),
                symbol: "arrow.up.bin",
                rows: vec![
                    row(
                        MARKS,
                        "Files with a download mark",
                        "macOS asks before it opens a program from the internet. The files of an archive get the mark of the archive.",
                        Control::Toggle(true),
                    ),
                    quarantine,
                    row(
                        12,
                        "When a file exists",
                        "",
                        choice(&["Ask", "Replace it", "Keep both", "Skip it"], 0),
                    ),
                ],
                ..Page::default()
            },
            formats_page(),
            Page {
                title: "Passwords".into(),
                symbol: "key",
                rows: vec![row(
                    40,
                    "Remembered passwords",
                    "They are in your keychain.",
                    button("Forget All…"),
                )],
                ..Page::default()
            },
        ],
    }
}

/// Mostly one table, as the Formats page is.
pub(crate) fn formats_page() -> Page {
    let formats = [
        ("ZIP", "zip, jar, docx, xlsx", "ArcForge", true),
        ("7-Zip", "7z", "Keka", true),
        ("RAR", "rar, r00, cbr", "ArcForge", true),
        ("TAR with gzip", "tar.gz, tgz", "Archive Utility", false),
        (
            "TAR with Zstandard",
            "tar.zst, tzst",
            "No application",
            false,
        ),
        ("Disk image", "dmg", "DiskImageMounter", false),
        ("CPIO", "cpio", "Archive Utility", true),
        ("Debian package", "deb", "No application", true),
    ];
    Page {
        title: "Formats".into(),
        symbol: "doc.zipper",
        rows: vec![
            row(
                22,
                "Open files of other applications as archives",
                "A document such as docx is a ZIP archive inside.",
                Control::Toggle(false),
            ),
            row(
                FORMATS,
                "Open in ArcForge",
                "Finder opens the checked formats with ArcForge.",
                Control::Table(Table {
                    columns: columns(&[("Format", 36), ("Extensions", 32), ("Opens with", 32)]),
                    rows: formats
                        .iter()
                        .zip(100..)
                        .map(|((name, extensions, application, checked), key)| TableRow {
                            key,
                            cells: vec![
                                (*name).into(),
                                (*extensions).into(),
                                (*application).into(),
                            ],
                            checked: *checked,
                            enabled: *name != "Disk image",
                            ..TableRow::default()
                        })
                        .collect(),
                    selected: Some(2),
                    filters: vec!["All".into(), "Archives".into(), "Images".into()],
                    checkable: true,
                    buttons: buttons(&[
                        (REVEAL, "Show Details…", true),
                        (23, "Use Defaults", false),
                    ]),
                    ..Table::default()
                }),
            ),
        ],
        ..Page::default()
    }
}

/// The list of formats as it is in Settings: with a search field, titles
/// that sort it, and the text of the selected format.
pub(crate) fn sortable() -> Form {
    let mut form = settings();
    form.page = 2;
    form.pages[2].rows.remove(0);
    let table = table(&mut form, FORMATS);
    table.checkable = false;
    table.sortable = true;
    table.search = Some(Search {
        hint: "Search Formats".into(),
        text: String::new(),
    });
    table.filters = [
        "All formats",
        "Can create",
        "Can edit",
        "Opened by ArcForge",
    ]
    .map(str::to_owned)
    .into();
    table.shows_detail = true;
    table.rows[2].detail = "RAR\nProvider: rars, part of ArcForge\n\nBrowse: verified".into();
    form
}

/// One page with two lists, as Select by Filter is: the rules, the fields of
/// the selected rule, and what the rules take.
pub(crate) fn rules() -> Form {
    let lines = |lines: &[&[&str]]| {
        lines
            .iter()
            .zip(1..)
            .map(|(cells, key)| TableRow {
                key,
                cells: cells.iter().map(|cell| (*cell).into()).collect(),
                enabled: true,
                ..TableRow::default()
            })
            .collect()
    };
    const PHOTO: &[&str] = &["photos/2026/a.jpg", "JPEG image", "2.1 MB", "In photos"];
    Form {
        title: "Select by Filter".into(),
        pages: vec![Page {
            title: "Select by Filter".into(),
            symbol: "line.3.horizontal.decrease.circle",
            rows: vec![
                row(
                    52,
                    "Filter",
                    "",
                    choice(&["New Filter", "Holiday Photos"], 1),
                ),
                row(
                    SAVE_AS,
                    "Save as",
                    "",
                    value("", "Name for a new saved filter"),
                ),
                row(
                    RULES,
                    "Rules",
                    "A folder that matches brings everything in it. Select a rule to change it.",
                    Control::Table(Table {
                        columns: columns(&[("", 100)]),
                        rows: lines(&[
                            &["Take entries that match all of these:"],
                            &["    Name is “photos”"],
                            &["Leave out entries that match any of these:"],
                            &["    Name matches pattern “*.txt”"],
                        ]),
                        selected: Some(1),
                        buttons: buttons(&[
                            (1, "Add Rule", true),
                            (2, "Add Group", true),
                            (3, "Remove", true),
                        ]),
                        short: true,
                        ..Table::default()
                    }),
                ),
                row(
                    54,
                    "Rule",
                    "",
                    choice(&["Name is", "Name matches regular expression"], 0),
                ),
                row(
                    VALUE,
                    "Value",
                    "The name of the file or folder, without its path.",
                    Control::Text {
                        value: "photos".into(),
                        hint: String::new(),
                        live: true,
                    },
                ),
                row(56, "Match case", "", Control::Toggle(false)),
                row(
                    AFFECTED,
                    "Affected entries: 28 files and 2 folders, 61.3 MB",
                    "28 of the files are taken through a matching folder.",
                    Control::Table(Table {
                        columns: columns(&[("Path", 50), ("Kind", 16), ("Size", 12), ("Why", 22)]),
                        rows: lines(&[PHOTO; 30]),
                        filters: vec!["Affected (30)".into(), "Undecided (2)".into()],
                        buttons: buttons(&[
                            (4, "Select", true),
                            (5, "Extract…", true),
                            (6, "Delete", true),
                        ]),
                        ..Table::default()
                    }),
                ),
            ],
            ..Page::default()
        }],
        ..Form::default()
    }
}

/// One table with a report under it.
pub(crate) fn activity(count: u32) -> Form {
    let rows = (0..count).map(|index| {
        let failed = index % 3 == 1;
        TableRow {
            key: 1_000 + index,
            cells: vec![
                format!("{:02}:{:02}", 14 - index / 60 % 14, 59 - index % 60),
                if failed { "Test" } else { "Extract" }.into(),
                format!("Photos from the summer {}.zip", index + 1),
                if failed {
                    "3 files are damaged"
                } else {
                    "Finished"
                }
                .into(),
            ],
            enabled: true,
            ..TableRow::default()
        }
    });
    Form {
        title: "Activity".into(),
        subtitle: String::new(),
        search_hint: "Search activity".into(),
        page: 0,
        accept: None,
        editor: None,
        assistant: None,
        edits: 0,
        pages: vec![Page {
            title: "Activity".into(),
            symbol: "",
            rows: vec![row(
                ACTIVITY,
                "Activity",
                "",
                Control::Table(Table {
                    columns: columns(&[
                        ("Time", 10),
                        ("Operation", 14),
                        ("Archive", 46),
                        ("Result", 30),
                    ]),
                    rows: rows.collect(),
                    filters: vec!["All".into(), "Running".into(), "Failed".into()],
                    buttons: buttons(&[(COPY, "Copy Report", false), (CLEAR, "Clear", true)]),
                    empty: "Operations appear here while ArcForge is open.".into(),
                    shows_detail: true,
                    ..Table::default()
                }),
            )],
            ..Page::default()
        }],
    }
}

/// The table of the row with `key`.
pub(crate) fn table(form: &mut Form, key: u16) -> &mut Table {
    form.pages
        .iter_mut()
        .flat_map(|page| &mut page.rows)
        .filter(|row| row.key == key)
        .find_map(|row| match &mut row.control {
            Control::Table(table) => Some(table),
            _ => None,
        })
        .expect("the form has the table")
}

/// A window to choose a row from, as Find a Command is.
pub(crate) fn chooser() -> Form {
    let mut form = activity(20);
    form.accept = Some(Accept {
        title: "Open".into(),
        button: COPY,
    });
    let table = table(&mut form, ACTIVITY);
    table.selected = Some(0);
    table.buttons[0].enabled = true;
    form
}

pub(crate) const FILES: u16 = 60;
pub(crate) const PURPOSE: u16 = 61;
pub(crate) const LEVEL: u16 = 62;
pub(crate) const ADVANCED: u16 = 63;
pub(crate) const PROTECT: u16 = 64;
pub(crate) const PASSWORD: u16 = 65;
pub(crate) const NO_NAMES: u16 = 66;
pub(crate) const NAME: u16 = 67;
pub(crate) const REMOVE: u16 = 3;
pub(crate) const SUGGESTED: &str = "six words to write down";

fn radio(options: &[(&str, &str, bool)], selected: usize) -> Control {
    Control::Radio {
        options: options
            .iter()
            .map(|(title, detail, enabled)| RadioOption {
                title: (*title).into(),
                detail: (*detail).into(),
                enabled: *enabled,
            })
            .collect(),
        selected: Some(selected),
    }
}

fn step(title: &str, state: &str, question: &str, symbol: &'static str, rows: Vec<Row>) -> Page {
    Page {
        title: title.into(),
        symbol,
        state: state.into(),
        question: question.into(),
        rows,
    }
}

/// An assistant with every kind of row that only it has.
pub(crate) fn assistant() -> Form {
    let files = Table {
        columns: columns(&[("Name", 52), ("Size", 18), ("Kind", 30)]),
        rows: (0..3)
            .map(|key| TableRow {
                key,
                cells: vec![
                    format!("Photo {key}.jpg"),
                    "2.4 MB".into(),
                    "JPG file".into(),
                ],
                detail: format!("/Users/ada/Pictures/Photo {key}.jpg"),
                enabled: true,
                ..TableRow::default()
            })
            .collect(),
        selected: Some(0),
        filters: ["Chosen", "All Contents", "Left Out"]
            .map(Into::into)
            .to_vec(),
        buttons: buttons(&[
            (1, "Add Files…", true),
            (2, "Add Folders…", true),
            (REMOVE, "Remove", true),
        ]),
        shows_detail: true,
        short: true,
        delete: Some(REMOVE),
        ..Table::default()
    };
    let way_out = |warning| Control::Note {
        warning,
        button: Some("Use 7z".into()),
    };
    Form {
        title: "New Archive".into(),
        pages: vec![
            step(
                "Files",
                "3 files, 7.2 MB",
                "What goes into the archive?",
                "doc.on.doc",
                vec![
                    row(FILES, "Files", "", Control::Table(files)),
                    row(
                        6,
                        "1 item cannot be packed. The rest can.",
                        "",
                        way_out(true),
                    ),
                    row(7, "Leave files out", "", Control::Disclosure(false)),
                ],
            ),
            step(
                "Purpose",
                "ZIP",
                "What is the archive for?",
                "questionmark.circle",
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
                "gauge",
                vec![
                    row(
                        LEVEL,
                        "Compression",
                        "Good for most files.",
                        Control::Scale {
                            stops: (0..10).map(|level| format!("Level {level}")).collect(),
                            selected: 6,
                            ends: ["Faster".into(), "Smaller".into()],
                        },
                    ),
                    row(ADVANCED, "Advanced", "", Control::Disclosure(true)),
                    row(
                        8,
                        "ZIP64",
                        "For files over 4 GB.",
                        choice(&["When it is needed", "Never"], 0),
                    ),
                ],
            ),
            step(
                "Protection",
                "No password yet",
                "Does it need a password?",
                "lock",
                vec![
                    row(
                        PROTECT,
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
                        way_out(false),
                    ),
                    row(
                        PASSWORD,
                        "Password",
                        "A forgotten password cannot be recovered.",
                        Control::NewPassword(NewPassword {
                            field: "Password".into(),
                            repeat: "Verify".into(),
                            reveal: "Show Password".into(),
                            suggest: "Suggest Password".into(),
                            matching: "The passwords match.".into(),
                            differing: "The passwords do not match.".into(),
                            button: "Set Password…".into(),
                            suggestion: Suggestion::new(|| Some(Secret::new(SUGGESTED.into()))),
                            entered: Suggestion::default(),
                        }),
                    ),
                ],
            ),
            step(
                "Save",
                "Desktop",
                "Where does it go?",
                "folder",
                vec![
                    row(NAME, "Name", "", value("Photos.zip", "")),
                    row(
                        9,
                        "Folder",
                        "/Users/ada/Desktop",
                        choice(&["Desktop", "Choose Folder…"], 0),
                    ),
                    row(
                        10,
                        "3 files, 7.2 MB, in “Photos.zip” in Desktop. Normal compression. No password.",
                        "",
                        Control::Note {
                            warning: false,
                            button: None,
                        },
                    ),
                ],
            ),
        ],
        assistant: Some(Assistant {
            status: "1 item cannot be packed.".into(),
            back: "Back".into(),
            forward: "Continue".into(),
            finish: "Create".into(),
            can_finish: true,
            locked: false,
            enter: None,
            question: None,
            brief: None,
        }),
        ..Form::default()
    }
}
