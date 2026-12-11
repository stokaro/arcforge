//! The forms of the tests and pictures.

use arcforge_form::{Accept, Column, Control, Form, Page, Row, Table, TableButton, TableRow};

pub(crate) const THEME: u16 = 1;
pub(crate) const HIDDEN: u16 = 2;
pub(crate) const FOLDER: u16 = 3;
pub(crate) const SUFFIX: u16 = 4;
pub(crate) const RESET: u16 = 5;
pub(crate) const MARKS: u16 = 10;
pub(crate) const FORMATS: u16 = 20;
pub(crate) const REVEAL: u16 = 21;
pub(crate) const ACTIVITY: u16 = 30;
pub(crate) const COPY: u16 = 1;
pub(crate) const CLEAR: u16 = 2;

pub(crate) fn row(key: u16, label: &str, detail: &str, control: Control) -> Row {
    Row {
        key,
        label: label.into(),
        detail: detail.into(),
        keywords: &[],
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
    }
}

fn columns(columns: &[(&str, u8)]) -> Vec<Column> {
    columns
        .iter()
        .map(|(title, width)| Column {
            title: (*title).into(),
            width: *width,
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
        search_hint: "Search settings".into(),
        page: 0,
        accept: None,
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
        search_hint: "Search activity".into(),
        page: 0,
        accept: None,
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
