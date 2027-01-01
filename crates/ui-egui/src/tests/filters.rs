//! Select by Filter (#47): the window takes the same entries as the command
//! line, shows them before it acts, and acts on nothing else.

use arcforge_core::archive::FilterRules;
use arcforge_core::settings::{Settings, saved::SavedList};
use arcforge_form::{Control, Form, FormEvent, Row, Table};

use super::*;
use crate::new_archive::platform_case;
use crate::{FilterStart, FormHost, FormUpdate, FormWindow};

const FILTER: FormWindow = FormWindow::Filter;
const SETTINGS: FormWindow = FormWindow::Settings;

/// The table that the core tests and the CLI tests run too.
fn cases() -> serde_json::Value {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/filter-cases.json"
    )))
    .unwrap()
}

fn rules(json: &str) -> FilterRules {
    FilterRules::from_json(json.as_bytes()).unwrap()
}

/// An archive with files in folders, one of which has no record.
fn archive() -> Fixture {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"readme.txt", b"readme"),
            (b"photos/a.jpg", b"a"),
            (b"photos/raw/b.raw", b"bb"),
            (b"photos/raw/b.txt", b"b"),
            (b"docs/guide.txt", b"guide"),
        ]),
    )
    .unwrap();
    fixture
}

fn opened_with(fixture: &Fixture, host: FormHost, context: &egui::Context) -> ArchiveWorkspace {
    let mut workspace = opened_workspace(fixture, context);
    workspace.set_form_host(host);
    workspace
}

/// Open the window with `json` as its rules, and wait for the list.
fn open_filter(workspace: &mut ArchiveWorkspace, json: &str, context: &egui::Context) {
    let name = workspace.saved_filters.free_name("Test");
    let id = workspace.saved_filters.add(&name, rules(json)).unwrap();
    workspace.dispatch_command(
        WorkspaceCommand::SelectByFilter(FilterStart::Saved(id)),
        context,
    );
    workspace.finish_filter(context);
}

fn form(workspace: &mut ArchiveWorkspace, window: FormWindow, context: &egui::Context) -> Form {
    workspace.form(window, context).expect("the window is open")
}

fn rows(workspace: &mut ArchiveWorkspace, window: FormWindow, context: &egui::Context) -> Vec<Row> {
    form(workspace, window, context)
        .pages
        .into_iter()
        .flat_map(|page| page.rows)
        .collect()
}

fn row(
    workspace: &mut ArchiveWorkspace,
    window: FormWindow,
    label: &str,
    context: &egui::Context,
) -> Row {
    rows(workspace, window, context)
        .into_iter()
        .find(|row| row.label == label)
        .unwrap_or_else(|| panic!("no row {label:?}"))
}

/// The list of what the filter takes. Its title has the numbers.
fn affected(workspace: &mut ArchiveWorkspace, context: &egui::Context) -> Row {
    rows(workspace, FILTER, context)
        .into_iter()
        .find(|row| row.label.starts_with("Affected entries"))
        .expect("the list of affected entries")
}

fn table(row: &Row) -> &Table {
    match &row.control {
        Control::Table(table) => table,
        other => panic!("not a table: {other:?}"),
    }
}

fn cells(row: &Row) -> Vec<Vec<String>> {
    table(row)
        .rows
        .iter()
        .map(|row| row.cells.clone())
        .collect()
}

fn first_cells(row: &Row) -> Vec<String> {
    cells(row)
        .into_iter()
        .map(|cells| cells[0].clone())
        .collect()
}

fn button_enabled(row: &Row, title: &str) -> bool {
    table(row)
        .buttons
        .iter()
        .find(|button| button.title == platform_case(title))
        .unwrap_or_else(|| panic!("no button {title:?}"))
        .enabled
}

fn press(
    workspace: &mut ArchiveWorkspace,
    window: FormWindow,
    row: &Row,
    title: &str,
    context: &egui::Context,
) {
    assert!(
        button_enabled(row, title),
        "{title} is unavailable: {row:?}"
    );
    press_anyway(workspace, window, row, title, context);
}

/// As a press that the window reports although the button is off by now.
fn press_anyway(
    workspace: &mut ArchiveWorkspace,
    window: FormWindow,
    row: &Row,
    title: &str,
    context: &egui::Context,
) {
    let table = table(row);
    let button = table
        .buttons
        .iter()
        .find(|button| button.title == platform_case(title))
        .unwrap();
    let event = FormEvent::TableButton {
        row: row.key,
        button: button.key,
        item: table.selection().map(|row| row.key),
    };
    workspace.apply_form_event(window, event, context);
}

fn press_affected(workspace: &mut ArchiveWorkspace, title: &str, context: &egui::Context) {
    let row = affected(workspace, context);
    press(workspace, FILTER, &row, title, context);
}

fn edit(
    workspace: &mut ArchiveWorkspace,
    window: FormWindow,
    label: &str,
    text: &str,
    context: &egui::Context,
) {
    let row = row(workspace, window, label, context);
    assert!(row.enabled, "{label} is unavailable");
    let event = FormEvent::Edit {
        row: row.key,
        text: text.into(),
    };
    workspace.apply_form_event(window, event, context);
}

fn choose(workspace: &mut ArchiveWorkspace, label: &str, option: &str, context: &egui::Context) {
    let row = row(workspace, FILTER, label, context);
    let Control::Choice { options, .. } = &row.control else {
        panic!("{label} is not a choice")
    };
    let option = options
        .iter()
        .position(|title| title == option)
        .unwrap_or_else(|| panic!("no option {option:?} in {options:?}"));
    workspace.apply_form_event(
        FILTER,
        FormEvent::Choose {
            row: row.key,
            option,
        },
        context,
    );
}

/// Let the list of the archive window follow Select, as its frames do.
fn finish_selection(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    for _ in 0..4 {
        workspace.take_form_updates(context);
        finish_job(workspace);
        workspace.finish_filter_selection(context);
    }
    assert!(workspace.selecting.is_none(), "the selection is not over");
}

/// The entries an operation on the selection would take.
fn selected_ids(workspace: &ArchiveWorkspace) -> Vec<EntryId> {
    let document = workspace.document.as_ref().unwrap();
    let mut ids = workspace.selected_entries.clone();
    ids.extend(workspace.selected);
    document
        .expand_selection(
            ids,
            workspace.selected_folders.clone(),
            &CancellationToken::new(),
        )
        .unwrap()
        .into_iter()
        .collect()
}

fn ids(value: &serde_json::Value) -> Vec<EntryId> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|id| EntryId::try_from(id.as_u64().unwrap()).unwrap())
        .collect()
}

const ALL_TEXT: &str = r#"{"version": 1, "include": {"name": {"test": "glob", "value": "*.txt"}}}"#;
const PHOTOS: &str = r#"{"version": 1, "include": {"name": {"test": "is", "value": "photos"}}}"#;

#[test]
fn select_takes_the_entries_of_the_shared_table_in_every_view() {
    let table = cases();
    let fixture = Fixture::new(b"unused.txt");
    let hex = table["archive"].as_str().unwrap();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
    fs::write(&fixture.path, bytes).unwrap();
    let context = egui::Context::default();
    let cases = table["cases"].as_array().unwrap();
    assert!(cases.len() > 30);
    for (number, case) in cases.iter().enumerate() {
        let name = case["name"].as_str().unwrap();
        let view = [
            ViewMode::Outline,
            ViewMode::List,
            ViewMode::FlatList,
            ViewMode::Columns,
            ViewMode::Icons,
        ][number % 5];
        let mut workspace = ArchiveWorkspace::default();
        workspace.open(fixture.path.clone(), &context);
        finish_job(&mut workspace);
        if case["filename_encoding"].as_str() == Some("cp866") {
            workspace.policy.archive.encoding = Some(FilenameEncoding::Cp866);
            workspace.filter(&context);
            finish_job(&mut workspace);
        }
        workspace.set_view(view, &context);
        finish_job(&mut workspace);
        // A search and an open folder must not narrow what the filter takes.
        workspace.query = "guide".into();
        workspace.filter(&context);
        finish_job(&mut workspace);

        open_filter(&mut workspace, &case["rules"].to_string(), &context);
        let list = affected(&mut workspace, &context);
        let undecided = ids(&case["undecided"]).len();
        let titles = &self::table(&list).filters;
        assert_eq!(
            titles
                .last()
                .is_some_and(|title| *title == format!("Undecided ({undecided})")),
            undecided != 0,
            "{name}: {titles:?}"
        );
        let partial = case["partial_folders"].as_u64().unwrap_or(0);
        assert_eq!(
            list.detail.contains("because something in"),
            partial != 0,
            "{name}: {}",
            list.detail
        );
        let expected = ids(&case["entries"]);
        if expected.is_empty() {
            assert_eq!(list.label, "Affected entries: none", "{name}");
            for button in ["Select", "Extract…", "Delete"] {
                assert!(!button_enabled(&list, button), "{name}");
            }
            continue;
        }
        press(&mut workspace, FILTER, &list, "Select", &context);
        assert!(!workspace.form_window_open(FILTER));
        finish_selection(&mut workspace, &context);
        assert!(workspace.error.is_none(), "{name}: {:?}", workspace.error);
        assert_eq!(selected_ids(&workspace), expected, "{name} in {view:?}");
        assert!(workspace.query.is_empty());
        #[cfg(target_os = "macos")]
        {
            assert!(workspace.take_filter_search_reset());
            assert!(!workspace.take_filter_search_reset());
            assert!(workspace.take_render_view_request(), "{name} in {view:?}");
        }
    }
}

#[test]
fn rules_made_in_the_window_show_what_they_take_after_every_step() {
    let fixture = archive();
    let context = egui::Context::default();
    let mut workspace = opened_with(&fixture, FormHost::Modeless, &context);
    workspace.dispatch_command(
        WorkspaceCommand::SelectByFilter(FilterStart::Last),
        &context,
    );
    workspace.finish_filter(&context);

    // The first rule waits for its value, and nothing is taken before.
    let list = affected(&mut workspace, &context);
    assert!(cells(&list).is_empty());
    assert!(!button_enabled(&list, "Select"));
    assert!(
        self::table(&list)
            .empty
            .starts_with("The filter cannot be used yet: "),
        "{}",
        self::table(&list).empty
    );
    let lines = first_cells(&row(&mut workspace, FILTER, "Rules", &context));
    assert_eq!(
        lines,
        [
            "Take entries that match all of these:",
            "    Name contains “” (incomplete)",
            "Leave nothing out",
        ]
    );

    edit(&mut workspace, FILTER, "Value", "photos", &context);
    assert_eq!(
        affected(&mut workspace, &context).label,
        "Affected entries: finding them…"
    );
    assert!(!button_enabled(
        &affected(&mut workspace, &context),
        "Select"
    ));
    workspace.finish_filter(&context);
    let list = affected(&mut workspace, &context);
    assert_eq!(list.label, "Affected entries: 3 files and 2 folders, 4 B");
    assert_eq!(
        list.detail,
        "3 of the files are taken through a matching folder."
    );
    assert_eq!(
        cells(&list)
            .iter()
            .map(|cells| (cells[0].as_str(), cells[3].as_str()))
            .collect::<Vec<_>>(),
        [
            ("photos/a.jpg", "In photos"),
            ("photos/raw/b.raw", "In photos"),
            ("photos/raw/b.txt", "In photos"),
            ("photos/", "All of it is taken"),
            ("photos/raw/", "All of it is taken"),
        ]
    );

    // An exception leaves out one file.
    let exclude = FormEvent::Select {
        row: row(&mut workspace, FILTER, "Rules", &context).key,
        item: Some(1),
    };
    workspace.apply_form_event(FILTER, exclude, &context);
    let rules = row(&mut workspace, FILTER, "Rules", &context);
    press(&mut workspace, FILTER, &rules, "Add Rule", &context);
    choose(&mut workspace, "Rule", "Name ends with", &context);
    edit(&mut workspace, FILTER, "Value", ".TXT", &context);
    workspace.finish_filter(&context);
    let list = affected(&mut workspace, &context);
    assert_eq!(first_cells(&list), ["photos/a.jpg", "photos/raw/b.raw"]);
    assert_eq!(
        list.detail,
        "2 of the files are taken through a matching folder."
    );

    // With its case, the rule takes nothing out.
    let case = row(&mut workspace, FILTER, "Match case", &context).key;
    workspace.apply_form_event(
        FILTER,
        FormEvent::Toggle {
            row: case,
            on: true,
        },
        &context,
    );
    workspace.finish_filter(&context);
    assert_eq!(cells(&affected(&mut workspace, &context)).len(), 5);

    // Closed and opened again, the window still has the rules.
    let before = row(&mut workspace, FILTER, "Rules", &context);
    workspace.apply_form_event(FILTER, FormEvent::Closed, &context);
    assert!(!workspace.form_window_open(FILTER));
    workspace.dispatch_command(
        WorkspaceCommand::SelectByFilter(FilterStart::Last),
        &context,
    );
    let after = row(&mut workspace, FILTER, "Rules", &context);
    assert_eq!(first_cells(&after), first_cells(&before));
    let rules = row(&mut workspace, FILTER, "Rules", &context);
    press(&mut workspace, FILTER, &rules, "Start Over", &context);
    let fresh = row(&mut workspace, FILTER, "Rules", &context);
    assert_eq!(first_cells(&fresh).len(), 3);
}

#[test]
fn a_rule_that_cannot_be_used_says_why_and_takes_nothing() {
    let fixture = archive();
    let context = egui::Context::default();
    let mut workspace = opened_with(&fixture, FormHost::Modeless, &context);
    open_filter(&mut workspace, ALL_TEXT, &context);
    assert_eq!(cells(&affected(&mut workspace, &context)).len(), 3);

    for (condition, value, reason) in [
        ("Name matches regular expression", "a(b", "Unclosed group."),
        (
            "Name matches pattern",
            "a[b",
            "The [ at character 2 is not closed.",
        ),
        (
            "Size is larger than",
            "ten",
            "Enter a whole number with a unit",
        ),
        #[cfg(target_os = "macos")]
        ("Size is larger than", "-1", "Enter a nonnegative size"),
        #[cfg(target_os = "macos")]
        ("Size is larger than", " −1 MiB", "Enter a nonnegative size"),
        ("Modified before", "yesterday", "Enter a date"),
    ] {
        choose(&mut workspace, "Rule", condition, &context);
        edit(&mut workspace, FILTER, "Value", value, &context);
        workspace.finish_filter(&context);
        let value = row(&mut workspace, FILTER, "Value", &context);
        assert!(
            value.detail.starts_with(reason),
            "{condition}: {}",
            value.detail
        );
        let list = affected(&mut workspace, &context);
        assert!(cells(&list).is_empty(), "{condition}");
        for button in ["Select", "Extract…", "Delete"] {
            assert!(!button_enabled(&list, button), "{condition}");
        }
        assert!(!row(&mut workspace, FILTER, "Save as", &context).enabled);
        // A press that was on its way does nothing either.
        press_anyway(&mut workspace, FILTER, &list, "Delete", &context);
        assert!(workspace.current.is_none() && workspace.form_window_open(FILTER));
    }
}

/// The value counts with every letter (#788). The run over the archive waits
/// until the user stops typing, also when the archive is large.
#[test]
fn a_typed_value_counts_at_once_and_the_archive_is_read_after_a_pause() {
    let fixture = archive();
    let context = egui::Context::default();
    let mut workspace = opened_with(&fixture, FormHost::Modeless, &context);
    workspace.dispatch_command(WorkspaceCommand::SelectByFilter(FilterStart::New), &context);
    workspace.finish_filter(&context);
    let window = form(&mut workspace, FILTER, &context);
    let [value, name] = ["Value", "Save as"].map(|label| {
        let mut rows = window.pages[0].rows.iter();
        rows.find(|row| row.label == label).unwrap().key
    });
    assert!(window.is_live(value));
    assert!(!window.is_live(name), "a name counts when it is complete");
    let edits = window.edits;

    let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let asked = delays.clone();
    context.set_repaint_observer(move |info| asked.lock().unwrap().push(info.delay));
    let at = |time: f64| {
        let mut output = context.run_ui(
            egui::RawInput {
                time: Some(time),
                ..Default::default()
            },
            |_| {},
        );
        output.textures_delta.clear();
    };
    for (time, text) in [(10.0, "r"), (10.2, "ra"), (10.4, "raw")] {
        at(time);
        edit(&mut workspace, FILTER, "Value", text, &context);
        // The rules follow at once, and the list says that it does not.
        let lines = first_cells(&row(&mut workspace, FILTER, "Rules", &context));
        assert_eq!(lines[1], format!("    Name contains “{text}”"));
        let list = affected(&mut workspace, &context);
        assert_eq!(list.label, "Affected entries: finding them…");
        assert!(!button_enabled(&list, "Select"));
        assert!(!workspace.filter_runs(), "{text} started a run");
    }
    assert_eq!(form(&mut workspace, FILTER, &context).edits, edits + 3);
    at(10.6);
    // An earlier repaint can already be waiting when the filter asks for
    // the frame at the end of its typing pause.
    context.request_repaint();
    delays.lock().unwrap().clear();
    form(&mut workspace, FILTER, &context);
    assert!(!workspace.filter_runs(), "the pause is not over");
    let requests = std::mem::take(&mut *delays.lock().unwrap());
    assert!(
        requests
            .iter()
            .any(|delay| (delay.as_secs_f64() - 0.05).abs() <= 1e-3),
        "a repaint is requested at the end of the pause: {requests:?}"
    );
    at(10.65);
    form(&mut workspace, FILTER, &context);
    assert!(workspace.filter_runs());
    workspace.finish_filter(&context);
    assert_eq!(
        first_cells(&affected(&mut workspace, &context)),
        ["photos/raw/b.raw", "photos/raw/b.txt", "photos/raw/"]
    );

    // On Mac a burst of changes to the rules or archive shares one pause.
    let case = row(&mut workspace, FILTER, "Match case", &context).key;
    let on = FormEvent::Toggle {
        row: case,
        on: true,
    };
    workspace.apply_form_event(FILTER, on, &context);
    form(&mut workspace, FILTER, &context);
    #[cfg(target_os = "macos")]
    {
        assert!(!workspace.filter_runs());
        at(10.90);
        form(&mut workspace, FILTER, &context);
    }
    assert!(workspace.filter_runs());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_filter_waits_for_the_last_archive_change_before_scanning_again() {
    let fixture = archive();
    let context = egui::Context::default();
    let mut workspace = opened_with(&fixture, FormHost::Modeless, &context);
    open_filter(&mut workspace, ALL_TEXT, &context);
    let at = |time| {
        let mut output = context.run_ui(
            egui::RawInput {
                time: Some(time),
                ..Default::default()
            },
            |_| {},
        );
        output.textures_delta.clear();
    };
    for (time, name) in [(1.0, "readme.md"), (1.125, "readme.rs")] {
        at(time);
        workspace.edit(
            EditAction::Rename {
                key: RowKey::Entry(0),
                name: name.into(),
            },
            &context,
        );
        finish_job(&mut workspace);
        assert!(workspace.error.is_none());
        let list = affected(&mut workspace, &context);
        for action in ["Select", "Extract…", "Delete"] {
            assert!(!button_enabled(&list, action));
        }
        assert!(!workspace.filter_runs());
    }
    at(1.374);
    form(&mut workspace, FILTER, &context);
    assert!(!workspace.filter_runs());
    at(1.375);
    form(&mut workspace, FILTER, &context);
    assert!(workspace.filter_runs());
    workspace.finish_filter(&context);
    let list = affected(&mut workspace, &context);
    assert_eq!(first_cells(&list), ["photos/raw/b.txt", "docs/guide.txt"]);
}

#[test]
fn another_state_of_the_archive_makes_the_list_again() {
    let fixture = archive();
    let context = egui::Context::default();
    let mut workspace = opened_with(&fixture, FormHost::Modeless, &context);
    open_filter(&mut workspace, ALL_TEXT, &context);
    let list = affected(&mut workspace, &context);
    assert_eq!(
        first_cells(&list),
        ["readme.txt", "photos/raw/b.txt", "docs/guide.txt"]
    );

    // A rename in the archive window beside it. The button of the old list
    // is pressed before the window hears of the change.
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(0),
            name: "readme.md".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    press_anyway(&mut workspace, FILTER, &list, "Delete", &context);
    assert!(workspace.current.is_none() && workspace.form_window_open(FILTER));
    assert!(!button_enabled(
        &affected(&mut workspace, &context),
        "Delete"
    ));
    workspace.finish_filter(&context);
    let list = affected(&mut workspace, &context);
    assert_eq!(first_cells(&list), ["photos/raw/b.txt", "docs/guide.txt"]);

    // Undo is another state, not the first one again.
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert_eq!(
        affected(&mut workspace, &context).label,
        "Affected entries: finding them…"
    );
    workspace.finish_filter(&context);
    assert_eq!(cells(&affected(&mut workspace, &context)).len(), 3);

    // Without an archive the rules stay, and nothing can be done with them.
    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    finish_job(&mut workspace);
    workspace.finish_filter(&context);
    let list = affected(&mut workspace, &context);
    assert!(cells(&list).is_empty());
    assert_eq!(
        self::table(&list).empty,
        "Open an archive to see what this filter takes."
    );
    assert!(!button_enabled(&list, "Select"));
    assert!(row(&mut workspace, FILTER, "Save as", &context).enabled);
}

#[test]
fn another_reading_of_the_names_makes_the_list_again() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"S\x9bren.txt", b"a"), (b"plain.txt", b"b")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_with(&fixture, FormHost::Modeless, &context);
    let read_as = |workspace: &mut ArchiveWorkspace, encoding| {
        let choice = FilenameChoice {
            encoding: Some(encoding),
            ..FilenameChoice::default()
        };
        workspace.preview_filename_choice(filename_review::ReviewScope::Archive, choice, &context);
        accept_filename_review(workspace, &context);
    };
    read_as(&mut workspace, FilenameEncoding::Cp850);
    open_filter(
        &mut workspace,
        r#"{"version": 1, "include": {"name": {"test": "contains", "value": "søren"}}}"#,
        &context,
    );
    let list = affected(&mut workspace, &context);
    assert_eq!(first_cells(&list), ["Søren.txt"]);

    read_as(&mut workspace, FilenameEncoding::Cp437);
    press_anyway(&mut workspace, FILTER, &list, "Select", &context);
    assert!(workspace.selecting.is_none() && workspace.form_window_open(FILTER));
    workspace.finish_filter(&context);
    assert_eq!(
        affected(&mut workspace, &context).label,
        "Affected entries: none"
    );
}

#[test]
fn delete_only_stages_and_undo_brings_everything_back() {
    let fixture = archive();
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    for host in [FormHost::Modeless, FormHost::Modal, FormHost::Drawn] {
        let mut workspace = opened_with(&fixture, host, &context);
        workspace.edit(
            EditAction::NewFolder {
                parent: "photos/".into(),
                name: "empty".into(),
            },
            &context,
        );
        finish_job(&mut workspace);
        workspace.edit(
            EditAction::Copy {
                keys: vec![RowKey::Entry(0)],
                destination: "photos/".into(),
            },
            &context,
        );
        finish_job(&mut workspace);
        open_filter(&mut workspace, PHOTOS, &context);
        assert_eq!(
            first_cells(&affected(&mut workspace, &context)).len(),
            7,
            "three files, a staged copy, a new folder and two folders"
        );
        press_affected(&mut workspace, "Delete", &context);
        workspace.take_form_updates(&context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let names = |workspace: &ArchiveWorkspace| {
            let document = workspace.document.as_ref().unwrap();
            let mut names: Vec<_> = document
                .snapshot
                .entries
                .iter()
                .filter(|entry| !document.edits.removed.contains(&entry.id))
                .chain(&document.staged)
                .map(|entry| entry.name.display.clone())
                .chain(document.folders.iter().map(ToString::to_string))
                .collect();
            names.sort();
            names
        };
        assert_eq!(
            names(&workspace),
            ["docs/", "docs/guide.txt", "readme.txt"],
            "{host:?} {}",
            workspace.status
        );
        assert_eq!(fs::read(&fixture.path).unwrap(), original);

        workspace.dispatch_command(WorkspaceCommand::Undo, &context);
        finish_job(&mut workspace);
        let restored = names(&workspace);
        assert!(
            restored.contains(&"photos/raw/b.raw".into()),
            "{restored:?}"
        );
        assert!(
            restored.contains(&"photos/readme.txt".into()),
            "{restored:?}"
        );
        assert!(restored.contains(&"photos/empty/".into()), "{restored:?}");
    }
}

#[test]
fn staged_files_are_selected_and_left_out_of_an_extraction() {
    let fixture = archive();
    let context = egui::Context::default();
    let mut workspace = opened_with(&fixture, FormHost::Modeless, &context);
    workspace.edit(
        EditAction::Copy {
            keys: vec![RowKey::Entry(0)],
            destination: "photos/raw/".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    open_filter(
        &mut workspace,
        r#"{"version": 1, "include": {"path": {"test": "is", "value": "photos/raw/readme.txt"}}}"#,
        &context,
    );
    let list = affected(&mut workspace, &context);
    assert_eq!(first_cells(&list), ["photos/raw/readme.txt"]);
    // It is not in the archive yet, so there is nothing to extract.
    assert!(!button_enabled(&list, "Extract…"));
    press(&mut workspace, FILTER, &list, "Select", &context);
    finish_selection(&mut workspace, &context);
    assert_eq!(
        workspace.selected_staged,
        BTreeSet::from(["photos/raw/readme.txt".to_owned()])
    );
    assert!(selected_ids(&workspace).is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_filter_extract_reveals_its_hidden_selection_without_changing_preferences() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b".env.txt", b"hidden"), (b"Public.bin", b"visible")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_with(&fixture, FormHost::Drawn, &context);
    workspace.query = "Public".into();
    workspace.filter(&context);
    finish_job(&mut workspace);
    open_filter(&mut workspace, ALL_TEXT, &context);
    press_affected(&mut workspace, "Extract…", &context);
    finish_selection(&mut workspace, &context);
    assert_eq!(selected_ids(&workspace), [0]);
    assert!(workspace.query.is_empty());
    assert!(workspace.take_filter_search_reset());
    assert!(workspace.take_render_view_request());
    assert!(workspace.hidden_files_shown());
    assert!(!workspace.stored.show_hidden_files());
    assert_eq!(
        workspace.native_picker_request.take(),
        Some(NativePickerPurpose::ExtractionParent {
            scope: ExtractionScope::Selected,
            keep_name: false,
        })
    );
}

#[test]
fn extract_selects_first_and_then_asks_where() {
    let fixture = archive();
    let context = egui::Context::default();
    for host in [FormHost::Modeless, FormHost::Modal, FormHost::Drawn] {
        let mut workspace = opened_with(&fixture, host, &context);
        open_filter(&mut workspace, ALL_TEXT, &context);
        // The window of the platform is on screen.
        if host != FormHost::Drawn {
            assert!(matches!(
                workspace.take_form_updates(&context).as_slice(),
                [(FILTER, FormUpdate::Show { modal, .. })] if *modal == (host == FormHost::Modal)
            ));
        }
        press_affected(&mut workspace, "Extract…", &context);
        finish_job(&mut workspace);
        if host == FormHost::Modal {
            // Nothing is asked over a window that still closes.
            workspace.finish_filter_selection(&context);
            assert!(workspace.native_picker_request.is_none());
        }
        finish_selection(&mut workspace, &context);
        assert_eq!(
            selected_ids(&workspace),
            [0, 3, 4],
            "{host:?} {}",
            workspace.status
        );
        assert_eq!(
            workspace.native_picker_request.take(),
            Some(NativePickerPurpose::ExtractionParent {
                scope: ExtractionScope::Selected,
                keep_name: false,
            })
        );
    }
}

/// The user saw the list, so the filter of the default preset takes nothing
/// from it. Its other choices count, as in every extraction.
#[test]
fn extract_takes_what_was_listed_whatever_the_default_preset_filters() {
    use arcforge_core::archive::preset::{DestinationPolicy, ExtractPreset, Preset};

    let fixture = archive();
    let context = egui::Context::default();
    let mut settings = Settings::default();
    let mut presets = settings.presets();
    let id = presets
        .add(
            "Unpack",
            Preset::Extract(ExtractPreset {
                destination: Some(DestinationPolicy::Folder(fixture.directory.clone())),
                skip_empty_folders: Some(true),
                preserve_metadata: Some(false),
                filter: Some(rules(
                    r#"{"version": 1, "include": {"name": {"test": "is", "value": "guide.txt"}}}"#,
                )),
                ..ExtractPreset::default()
            }),
        )
        .unwrap();
    settings.set_presets(&presets);
    settings.set_default_preset(&id).unwrap();
    let file = fixture.directory.join("settings.json");
    settings.save(&file).unwrap();

    let mut workspace = opened_with(&fixture, FormHost::Modeless, &context);
    workspace.load_settings(file, &context);
    open_filter(&mut workspace, ALL_TEXT, &context);
    press_affected(&mut workspace, "Extract…", &context);
    finish_selection(&mut workspace, &context);
    assert!(workspace.extraction.open, "the preset says where");
    assert_eq!(
        workspace.extraction_preset_note().as_deref(),
        Some("Preset “Unpack”.")
    );
    assert!(workspace.extraction_defaults.skip_empty_folders);
    workspace.start_extraction(&context);
    finish_job(&mut workspace);
    let target = workspace.extraction.target();
    for name in ["readme.txt", "photos/raw/b.txt", "docs/guide.txt"] {
        assert!(target.join(name).exists(), "{name}: {}", workspace.status);
    }
    assert!(!target.join("photos/a.jpg").exists());

    // The same preset keeps its filter in an extraction from the menu.
    workspace.close_extraction_sheet();
    workspace.dispatch_command(WorkspaceCommand::ExtractAll, &context);
    let note = workspace.extraction_preset_note().unwrap();
    assert!(note.contains("Filter: "), "{note}");
}

#[test]
fn a_frame_of_the_archive_window_carries_the_selection_out() {
    let fixture = archive();
    let context = egui::Context::default();
    let mut workspace = opened_with(&fixture, FormHost::Drawn, &context);
    open_filter(&mut workspace, ALL_TEXT, &context);
    let frame = |workspace: &mut ArchiveWorkspace, index| {
        native_workspace_frame(
            &context,
            workspace,
            egui::vec2(1100.0, 800.0),
            index,
            vec![],
        );
        finish_job(workspace);
    };
    frame(&mut workspace, 1);
    press_affected(&mut workspace, "Select", &context);
    for index in 2..6 {
        frame(&mut workspace, index);
    }
    assert_eq!(selected_ids(&workspace), [0, 3, 4]);
    assert_eq!(
        workspace.expanded_folders,
        BTreeSet::from(["docs/".into(), "photos/".into(), "photos/raw/".into()])
    );
    assert_eq!(workspace.status, "The filter selected 3 files.");
}

#[test]
fn a_long_list_is_split_into_parts_that_show_every_entry() {
    let names: Vec<String> = (0..2_300)
        .map(|number| format!("{number:04}.txt"))
        .collect();
    let entries: Vec<(&[u8], &[u8])> = names
        .iter()
        .map(|name| (name.as_bytes(), b"x".as_slice()))
        .collect();
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_with(&fixture, FormHost::Modeless, &context);
    open_filter(&mut workspace, ALL_TEXT, &context);
    let list = affected(&mut workspace, &context);
    assert_eq!(list.label, "Affected entries: 2,300 files, 2.2 KiB");
    assert_eq!(
        self::table(&list).filters,
        [
            "Affected 1–1,000",
            "Affected 1,001–2,000",
            "Affected 2,001–2,300"
        ]
    );
    let mut seen = first_cells(&list);
    for filter in 1..3 {
        let event = FormEvent::Filter {
            row: list.key,
            filter,
        };
        workspace.apply_form_event(FILTER, event, &context);
        seen.extend(first_cells(&affected(&mut workspace, &context)));
    }
    assert_eq!(seen, names);
}

#[test]
fn entries_the_rules_cannot_decide_are_listed_and_never_taken() {
    let table = cases();
    let fixture = Fixture::new(b"unused.txt");
    let hex = table["archive"].as_str().unwrap();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
    fs::write(&fixture.path, bytes).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_with(&fixture, FormHost::Modeless, &context);
    open_filter(
        &mut workspace,
        r#"{"version": 1, "include": {"modified": {"test": "older_than", "value": "365d"}}}"#,
        &context,
    );
    let list = affected(&mut workspace, &context);
    assert!(!first_cells(&list).contains(&"no-date.txt".into()));
    assert!(
        list.detail
            .contains("1 entry is left out, as the archive does not say what a rule asks for."),
        "{}",
        list.detail
    );
    let filter = self::table(&list).filters.len() - 1;
    let event = FormEvent::Filter {
        row: list.key,
        filter,
    };
    workspace.apply_form_event(FILTER, event, &context);
    let undecided = affected(&mut workspace, &context);
    assert_eq!(
        cells(&undecided)[0],
        ["no-date.txt", "Plain text", "9 B", "No date"]
    );
}

#[test]
fn filters_are_saved_and_changed_only_by_the_rows_that_say_so() {
    let fixture = archive();
    let path = fixture.path.with_file_name("filters.json");
    let context = egui::Context::default();
    let mut workspace = opened_with(&fixture, FormHost::Modeless, &context);
    workspace.load_settings(path.clone(), &context);
    workspace.dispatch_command(WorkspaceCommand::SelectByFilter(FilterStart::New), &context);
    edit(&mut workspace, FILTER, "Value", "raw", &context);
    workspace.finish_filter(&context);
    let shipped = workspace.saved_filters.items().len();
    edit(&mut workspace, FILTER, "Save as", "Raw photos", &context);
    assert_eq!(workspace.saved_filters.items().len(), shipped + 1);
    let saved = |workspace: &ArchiveWorkspace| {
        let item = workspace.saved_filters.named("Raw photos").unwrap();
        item.value.clone().unwrap()
    };
    let first = saved(&workspace);

    // The search of the archive window is another thing.
    for command in [
        WorkspaceCommand::SearchQuery("guide".into()),
        WorkspaceCommand::FilesSearchQuery("*.zip".into()),
    ] {
        workspace.dispatch_command(command, &context);
        finish_job(&mut workspace);
    }
    assert_eq!(saved(&workspace), first);
    assert_eq!(workspace.query, "guide");

    // Other rules stay in the window until they are saved.
    edit(&mut workspace, FILTER, "Value", "jpg", &context);
    workspace.finish_filter(&context);
    assert_eq!(saved(&workspace), first);
    assert_eq!(workspace.query, "guide");
    let rules = row(&mut workspace, FILTER, "Rules", &context);
    press(&mut workspace, FILTER, &rules, "Save Changes", &context);
    assert_ne!(saved(&workspace), first);
    let rules = row(&mut workspace, FILTER, "Rules", &context);
    assert!(!button_enabled(&rules, "Save Changes"));

    // A name belongs to one filter, and the refused one stays to correct.
    edit(&mut workspace, FILTER, "Save as", "raw photos", &context);
    let refused = row(&mut workspace, FILTER, "Save as", &context);
    assert_eq!(refused.detail, "This name is in use. Choose another one.");
    assert!(matches!(&refused.control, Control::Text { value, .. } if value == "raw photos"));
    edit(&mut workspace, FILTER, "Save as", "Others", &context);
    assert_eq!(workspace.saved_filters.items().len(), shipped + 2);

    let list = workspace.saved_filters.clone();
    drop(workspace);
    let mut again = ArchiveWorkspace::default();
    again.load_settings(path, &context);
    let items = |list: &SavedList<FilterRules>| {
        list.items()
            .iter()
            .map(|item| (item.id.clone(), item.name.clone(), item.value.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(items(&again.saved_filters), items(&list));
}

#[test]
fn rules_that_are_not_saved_come_back_with_their_filter() {
    let fixture = archive();
    let context = egui::Context::default();
    let mut workspace = opened_with(&fixture, FormHost::Modeless, &context);
    let value = |workspace: &mut ArchiveWorkspace| match row(workspace, FILTER, "Value", &context)
        .control
    {
        Control::Text { value, .. } => value,
        control => panic!("{control:?}"),
    };
    let start_over = |workspace: &mut ArchiveWorkspace| {
        let row = row(workspace, FILTER, "Rules", &context);
        press(workspace, FILTER, &row, "Start Over", &context);
    };
    workspace.dispatch_command(WorkspaceCommand::SelectByFilter(FilterStart::New), &context);
    let rules = row(&mut workspace, FILTER, "Rules", &context);
    assert!(!button_enabled(&rules, "Start Over"));
    edit(&mut workspace, FILTER, "Value", "raw", &context);
    edit(&mut workspace, FILTER, "Save as", "Raw photos", &context);
    let rules = row(&mut workspace, FILTER, "Rules", &context);
    assert!(!button_enabled(&rules, "Start Over"));
    edit(&mut workspace, FILTER, "Value", "jpg", &context);

    // New rules, also unfinished ones, stay while another filter is open.
    choose(
        &mut workspace,
        "Filter",
        &platform_case("New Filter"),
        &context,
    );
    assert_eq!(value(&mut workspace), "");
    edit(&mut workspace, FILTER, "Value", "docs", &context);
    choose(&mut workspace, "Filter", "Raw photos", &context);
    assert_eq!(value(&mut workspace), "jpg");
    let rules = row(&mut workspace, FILTER, "Rules", &context);
    assert!(button_enabled(&rules, "Save Changes"));
    choose(
        &mut workspace,
        "Filter",
        &platform_case("New Filter"),
        &context,
    );
    assert_eq!(value(&mut workspace), "docs");
    start_over(&mut workspace);
    assert_eq!(value(&mut workspace), "");

    // The window closed with them, and Settings opens another filter.
    let id = workspace
        .saved_filters
        .named("Raw photos")
        .unwrap()
        .id
        .clone();
    let open = |start| WorkspaceCommand::SelectByFilter(start);
    edit(&mut workspace, FILTER, "Value", "notes", &context);
    workspace.apply_form_event(FILTER, FormEvent::Closed, &context);
    workspace.dispatch_command(open(FilterStart::Saved(id.clone())), &context);
    assert_eq!(value(&mut workspace), "jpg");
    start_over(&mut workspace);
    assert_eq!(value(&mut workspace), "raw");
    workspace.dispatch_command(open(FilterStart::New), &context);
    assert_eq!(value(&mut workspace), "notes");

    // Changes to a filter that is removed go with it.
    workspace.dispatch_command(open(FilterStart::Saved(id)), &context);
    edit(&mut workspace, FILTER, "Value", "png", &context);
    workspace.dispatch_command(open(FilterStart::New), &context);
    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    let list = row(&mut workspace, SETTINGS, "Saved filters", &context);
    let at = first_cells(&list)
        .iter()
        .position(|name| name == "Raw photos")
        .unwrap();
    let select = FormEvent::Select {
        row: list.key,
        item: Some(table(&list).rows[at].key),
    };
    workspace.apply_form_event(SETTINGS, select, &context);
    let list = row(&mut workspace, SETTINGS, "Saved filters", &context);
    press(&mut workspace, SETTINGS, &list, "Remove", &context);
    assert!(workspace.saved_filters.named("Raw photos").is_none());
    assert_eq!(value(&mut workspace), "notes");
}

/// Each window of ArcForge on Windows and Linux is a process of its own.
#[test]
fn two_windows_that_save_filters_keep_the_filters_of_both() {
    let fixture = archive();
    let path = fixture.path.with_file_name("two-windows.json");
    let context = egui::Context::default();
    // Both read the file before either has written to it.
    let windows: Vec<_> = (0..2)
        .map(|_| {
            let mut workspace = opened_with(&fixture, FormHost::Modeless, &context);
            workspace.load_settings(path.clone(), &context);
            workspace
                .dispatch_command(WorkspaceCommand::SelectByFilter(FilterStart::New), &context);
            workspace
        })
        .collect();
    for (mut workspace, name) in windows.into_iter().zip(["First", "Second"]) {
        edit(&mut workspace, FILTER, "Value", "raw", &context);
        edit(&mut workspace, FILTER, "Save as", name, &context);
        assert!(workspace.saved_filters.named(name).is_some());
        // Closing the window waits until its changes are in the file.
        drop(workspace);
    }
    let mut later = ArchiveWorkspace::default();
    let shipped = later.saved_filters.items().len();
    later.load_settings(path, &context);
    assert_eq!(later.saved_filters.items().len(), shipped + 2);
    for name in ["First", "Second"] {
        assert!(later.saved_filters.named(name).is_some(), "{name}");
    }
}

#[test]
fn settings_lists_names_copies_and_removes_filters() {
    let fixture = archive();
    let path = fixture.path.with_file_name("filter-settings.json");
    fs::write(
        &path,
        r#"{"schema": 1, "filters": [
            {"id": "a", "name": "Text", "value": {"version": 1, "include": {"name": {"test": "glob", "value": "*.txt"}}}},
            {"id": "b", "name": "Later", "value": {"version": 9, "include": {"mood": "good"}}}
        ]}"#,
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_form_host(FormHost::Modal);
    workspace.load_settings(path.clone(), &context);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    let list =
        |workspace: &mut ArchiveWorkspace| row(workspace, SETTINGS, "Saved filters", &context);
    let select = |workspace: &mut ArchiveWorkspace, at: usize| {
        let row = list(workspace);
        let event = FormEvent::Select {
            row: row.key,
            item: Some(table(&row).rows[at].key),
        };
        workspace.apply_form_event(SETTINGS, event, &context);
    };
    let shown = cells(&list(&mut workspace));
    assert_eq!(shown[0][0], "Text");
    assert_eq!(shown[0][1], "Name matches pattern “*.txt”");
    assert!(shown[1][1].contains("newer"), "{shown:?}");

    // A filter this version cannot read is kept, and can be removed.
    select(&mut workspace, 1);
    let row = list(&mut workspace);
    assert!(!button_enabled(&row, "Edit…") && !button_enabled(&row, "Copy as JSON"));
    select(&mut workspace, 0);
    edit(&mut workspace, SETTINGS, "Filter name", "Texts", &context);
    let row = list(&mut workspace);
    press(&mut workspace, SETTINGS, &row, "Duplicate", &context);
    assert_eq!(
        first_cells(&list(&mut workspace)),
        ["Texts", "Texts copy", "Later"]
    );
    // The copy is selected: its name is the one to change.
    edit(&mut workspace, SETTINGS, "Filter name", "Later", &context);
    let name = self::row(&mut workspace, SETTINGS, "Filter name", &context);
    assert_eq!(name.detail, "This name is in use. Choose another one.");
    assert!(matches!(&name.control, Control::Text { value, .. } if value == "Later"));

    let row = list(&mut workspace);
    let mut output = context.run_ui(egui::RawInput::default(), |_| {
        press(&mut workspace, SETTINGS, &row, "Copy as JSON", &context);
    });
    output.textures_delta.clear();
    let copied = output
        .platform_output
        .commands
        .iter()
        .find_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
        .expect("the filter is on the clipboard");
    assert_eq!(rules(&copied), rules(ALL_TEXT));

    // Edit closes Settings, which holds the archive window, and then opens
    // the rules. That needs no archive.
    let row = list(&mut workspace);
    workspace.take_form_updates(&context);
    press(&mut workspace, SETTINGS, &row, "Edit…", &context);
    assert!(!workspace.form_window_open(SETTINGS));
    workspace.take_form_updates(&context);
    workspace.take_form_updates(&context);
    assert!(workspace.form_window_open(FILTER));
    workspace.finish_filter(&context);
    let filter = self::row(&mut workspace, FILTER, "Filter", &context);
    assert!(
        matches!(&filter.control, Control::Choice { options, selected: 2 }
            if options[1..] == ["Texts", "Texts copy"]),
        "{filter:?}"
    );
    workspace.apply_form_event(FILTER, FormEvent::Closed, &context);

    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    select(&mut workspace, 2);
    let row = list(&mut workspace);
    press(&mut workspace, SETTINGS, &row, "Remove", &context);
    assert_eq!(first_cells(&list(&mut workspace)), ["Texts", "Texts copy"]);
    drop(workspace);
    let saved = Settings::load(&path).unwrap().saved::<FilterRules>();
    assert_eq!(
        saved
            .items()
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        ["Texts", "Texts copy"]
    );
}
