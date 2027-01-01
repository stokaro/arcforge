//! Settings, Activity and Find a Command as the workspace describes them
//! (#142, #144, #146, #147).

use std::collections::HashSet;
use std::sync::Mutex;

use arcforge_core::activity::ActivityRetention;
use arcforge_core::settings::AppleDoublePolicy;
use arcforge_core::settings::{Settings, SizeUnits, ToolbarItem, ToolbarLabels, ZipWriteProfile};
use arcforge_form::{Control, Form, FormEvent, Row, Table};

use super::*;
use crate::new_archive::platform_case;
use crate::{Application, Applications, DefaultChange, FormHost, FormUpdate, FormWindow};

const SETTINGS: FormWindow = FormWindow::Settings;
const ACTIVITY: FormWindow = FormWindow::Activity;
const COMMANDS: FormWindow = FormWindow::Commands;

/// A workspace whose windows the platform shows.
fn hosted(host: FormHost) -> ArchiveWorkspace {
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_form_host(host);
    workspace
}

fn form(workspace: &mut ArchiveWorkspace, window: FormWindow, context: &egui::Context) -> Form {
    workspace.form(window, context).expect("the window is open")
}

fn row(workspace: &mut ArchiveWorkspace, label: &str, context: &egui::Context) -> Row {
    form(workspace, SETTINGS, context)
        .pages
        .into_iter()
        .flat_map(|page| page.rows)
        .find(|row| row.label == label)
        .unwrap_or_else(|| panic!("no row {label:?}"))
}

fn table(row: &Row) -> &Table {
    match &row.control {
        Control::Table(table) => table,
        other => panic!("not a table: {other:?}"),
    }
}

fn only_table(form: &Form) -> &Table {
    table(&form.pages[0].rows[0])
}

/// Press the table button with `title`, for the row selected now.
fn press_button(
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
        .unwrap_or_else(|| panic!("no button {title:?}"));
    assert!(button.enabled, "{title} is unavailable");
    let event = FormEvent::TableButton {
        row: row.key,
        button: button.key,
        item: table.selection().map(|row| row.key),
    };
    workspace.apply_form_event(window, event, context);
}

fn choose(workspace: &mut ArchiveWorkspace, label: &str, option: usize, context: &egui::Context) {
    let row = row(workspace, label, context).key;
    workspace.apply_form_event(SETTINGS, FormEvent::Choose { row, option }, context);
}

fn toggle(workspace: &mut ArchiveWorkspace, label: &str, on: bool, context: &egui::Context) {
    let row = row(workspace, label, context).key;
    workspace.apply_form_event(SETTINGS, FormEvent::Toggle { row, on }, context);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_extraction_options_apply_to_the_next_sheet_and_survive_a_restart() {
    let fixture = Fixture::new(b"Notes.txt");
    let path = fixture.path.with_file_name("preferences.json");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_form_host(FormHost::Modeless);
    workspace.set_native_extraction_form_attached(true);
    workspace.load_settings(path.clone(), &context);
    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    let parent = fixture.path.parent().unwrap().to_owned();
    let review = |workspace: &mut ArchiveWorkspace, keep| {
        workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), keep);
        workspace.native_extraction_form().unwrap()
    };
    let label = "Open Extract with all options";
    assert_eq!(
        row(&mut workspace, label, &context).control,
        Control::Toggle(false)
    );
    assert!(!review(&mut workspace, false).expanded);
    toggle(&mut workspace, label, true, &context);
    assert!(!workspace.native_extraction_form().unwrap().expanded);
    assert!(!review(&mut workspace, true).expanded);
    assert!(review(&mut workspace, false).expanded);
    workspace.settings_saver = None;
    let mut saved = Settings::load(&path).unwrap();
    assert!(saved.extraction_options());
    assert!(!saved.new_archive_steps());
    saved.reset_owned();
    assert!(!saved.extraction_options());
    toggle(&mut workspace, label, false, &context);
    assert!(review(&mut workspace, true).expanded);
    assert!(!review(&mut workspace, false).expanded);
}

#[test]
fn every_choice_in_settings_is_saved_and_comes_back_after_a_restart() {
    let fixture = Fixture::new(b"unused.txt");
    let path = fixture.path.with_file_name("every-choice.json");
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    workspace.load_settings(path.clone(), &context);
    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);

    choose(&mut workspace, "Appearance", 2, &context);
    choose(&mut workspace, "File sizes", 1, &context);
    toggle(&mut workspace, "Use relative dates", true, &context);
    toggle(&mut workspace, "Show hidden items in Files", true, &context);
    toggle(&mut workspace, "List every volume of a set", true, &context);
    toggle(
        &mut workspace,
        "Leave out the download mark",
        true,
        &context,
    );
    toggle(
        &mut workspace,
        if cfg!(target_os = "macos") {
            "Open Extract with all options"
        } else {
            "Show more options when extracting"
        },
        true,
        &context,
    );
    choose(&mut workspace, "macOS metadata in archives", 1, &context);
    choose(&mut workspace, "ZIP write limits", 2, &context);
    choose(&mut workspace, "Keep the activity log", 1, &context);
    let concurrency = "Concurrent operations";
    assert_eq!(
        row(&mut workspace, concurrency, &context).control,
        Control::Choice {
            options: ["Automatic", "1", "2", "3", "4"]
                .map(str::to_owned)
                .to_vec(),
            selected: 0,
        }
    );
    choose(&mut workspace, concurrency, 1, &context);
    choose(&mut workspace, concurrency, usize::MAX, &context);
    assert_eq!(
        workspace.operations.concurrency,
        arcforge_core::jobs::JobConcurrency::One
    );
    choose(&mut workspace, concurrency, 3, &context);

    let list = row(&mut workspace, "Not archives", &context).key;
    workspace.apply_form_event(
        SETTINGS,
        FormEvent::Edit {
            row: list,
            text: " .DOCX; cbz, docx".into(),
        },
        &context,
    );
    // Compare two forms after the system named the applications.
    settled_formats(&mut workspace, &context);
    let shown = Form {
        edits: 0,
        ..form(&mut workspace, SETTINGS, &context)
    };
    drop(workspace);

    let settings = Settings::load(&path).unwrap();
    assert_eq!(settings.appearance(), Appearance::ALL[2]);
    assert_eq!(settings.size_units(), SizeUnits::Decimal);
    assert!(settings.relative_dates());
    assert!(settings.show_hidden_files());
    assert!(settings.list_every_volume());
    assert!(settings.leave_out_download_mark());
    assert!(settings.extraction_options());
    assert_eq!(settings.apple_double(), AppleDoublePolicy::AVAILABLE[1]);
    assert_eq!(settings.zip_write_profile(), ZipWriteProfile::ALL[2]);
    assert_eq!(settings.activity_retention(), ActivityRetention::Last100);
    assert_eq!(
        settings.job_concurrency(),
        arcforge_core::jobs::JobConcurrency::Three
    );
    assert_eq!(settings.not_archives(), ["docx", "cbz"]);

    let mut workspace = hosted(FormHost::Modeless);
    workspace.load_settings(path, &context);
    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    settled_formats(&mut workspace, &context);
    assert_eq!(form(&mut workspace, SETTINGS, &context), shown);
    crate::display::choose(SizeUnits::default(), false);
}

#[cfg(target_os = "macos")]
#[test]
fn the_preview_viewer_choice_is_saved_and_used_by_the_next_preview() {
    const LABEL: &str = "Use system viewer for previews";
    use crate::quick_look::Phase;

    let fixture = Fixture::new(b"photo.png");
    let mut image = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut image, image::ImageFormat::Png)
        .unwrap();
    fs::write(&fixture.path, stored_zip(b"photo.png", image.get_ref())).unwrap();
    let settings = fixture.path.with_file_name("settings.json");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_form_host(FormHost::Modeless);
    workspace.load_settings(settings.clone(), &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.open_preview_window(&context);
    assert!(matches!(workspace.quick_look_phase, Phase::Deciding));

    let mut second = opened_workspace(&fixture, &context);
    second.load_settings(settings.clone(), &context);
    second.share_preview_viewer_with(&workspace);
    second.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut second);

    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    assert_eq!(
        row(&mut workspace, LABEL, &context).control,
        Control::Toggle(true)
    );
    // A second document must use the live choice even while the settings file is locked.
    let (locked, lock_ready) = std::sync::mpsc::channel();
    let (unlock, worker_can_finish) = std::sync::mpsc::channel();
    let locked_path = settings.clone();
    let worker = std::thread::spawn(move || {
        arcforge_core::settings::update(&locked_path, |_| {
            locked.send(()).unwrap();
            let _ = worker_can_finish.recv();
        })
        .unwrap();
    });
    lock_ready
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    toggle(&mut workspace, LABEL, false, &context);
    assert!(matches!(workspace.quick_look_phase, Phase::Deciding));
    second.open_preview_window(&context);
    assert!(matches!(second.quick_look_phase, Phase::ArcForge));
    workspace.close_preview_window();
    workspace.open_preview_window(&context);
    assert!(matches!(workspace.quick_look_phase, Phase::ArcForge));
    unlock.send(()).unwrap();
    worker.join().unwrap();
    drop(workspace);

    let mut reopened = hosted(FormHost::Modeless);
    reopened.load_settings(settings, &context);
    reopened.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    assert_eq!(
        row(&mut reopened, LABEL, &context).control,
        Control::Toggle(false)
    );
}

#[test]
fn settings_from_a_newer_version_show_that_changes_last_until_quit() {
    let fixture = Fixture::new(b"unused.txt");
    let path = fixture.path.with_file_name("settings.json");
    let future = br#" {"schema_version":99, "appearance":"dark", "future":true} "#;
    fs::write(&path, future).unwrap();
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);

    workspace.load_settings(path.clone(), &context);
    assert_eq!(workspace.appearance, Appearance::Dark);
    let output = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1024.0, 700.0),
        0,
        vec![],
    );
    assert!(painted_text_rect(&output, crate::preferences::NEWER_SETTINGS_NOTICE).is_some());
    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    let settings = form(&mut workspace, SETTINGS, &context);
    assert_eq!(
        settings.pages[0]
            .rows
            .iter()
            .filter(|row| row.label.contains("until you quit"))
            .count(),
        1
    );

    workspace.status = "Ready".into();
    toggle(&mut workspace, "Show hidden items in Files", true, &context);
    assert!(workspace.hidden_files_shown());
    assert_eq!(workspace.status, "Ready");
    drop(workspace);
    assert_eq!(fs::read(&path).unwrap(), future);
}

#[test]
fn the_newer_settings_notice_survives_startup_open_and_appears_once() {
    use crate::preferences::NEWER_SETTINGS_NOTICE;

    let fixture = Fixture::new(b"entry.txt");
    let path = fixture.path.with_file_name("settings.json");
    fs::write(&path, br#"{"schema_version":99}"#).unwrap();
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    workspace.load_settings(path, &context);
    workspace.initial_path = Some(fixture.path.clone());
    let size = egui::vec2(1024.0, 700.0);

    let opening = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    assert!(painted_text_rect(&opening, NEWER_SETTINGS_NOTICE).is_some());
    finish_job(&mut workspace);
    let opened = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    assert!(painted_text_rect(&opened, NEWER_SETTINGS_NOTICE).is_some());

    workspace.settings_notice_deadline = Some(std::time::Instant::now());
    let expired = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    assert!(painted_text_rect(&expired, NEWER_SETTINGS_NOTICE).is_none());
}

/// The keys name rows in events, and search reaches every one of them.
#[test]
fn every_setting_has_its_own_key_an_explanation_and_is_found_by_its_name() {
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    workspace.open_settings(None);
    let form = form(&mut workspace, SETTINGS, &context);
    let mut keys = HashSet::new();
    for (index, page) in form.pages.iter().enumerate() {
        assert!(!page.symbol.is_empty(), "{}", page.title);
        for (place, row) in page.rows.iter().enumerate() {
            assert!(keys.insert(row.key), "{} shares its key", row.label);
            assert!(!row.detail.is_empty(), "{} has no explanation", row.label);
            let hits = form.search(&row.label);
            assert!(
                hits.iter().any(|hit| hit.page == index && hit.row == place),
                "search does not find {}",
                row.label
            );
        }
    }
    for (synonym, label) in [
        ("theme", "Appearance"),
        ("quarantine", "Leave out the download mark"),
        ("mark of the web", "Leave out the download mark"),
        ("codepage", "Filename encoding"),
        ("docx", "Not archives"),
        ("favorites", "Folders in Files"),
        ("transcript", "Keep the activity log"),
        ("association", "Formats"),
    ] {
        let found = form.results(synonym);
        assert!(
            found.rows.iter().any(|row| row.label == label),
            "{synonym} does not find {label}"
        );
    }
}

#[test]
fn settings_wait_for_a_picker_or_a_running_operation() {
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modal);
    let opens = |workspace: &mut ArchiveWorkspace| {
        workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
        workspace.dispatch_command(WorkspaceCommand::FindCommand, &context);
        let open = [SETTINGS, COMMANDS].map(|window| workspace.form_window_open(window));
        workspace.apply_form_event(SETTINGS, FormEvent::Closed, &context);
        workspace.apply_form_event(COMMANDS, FormEvent::Closed, &context);
        open[0] || open[1]
    };
    workspace.request_open_archive();
    assert!(!opens(&mut workspace), "a chooser is queued");
    workspace.native_picker_request = None;
    let (picker, result) = controlled_picker(workspace.generation, &context);
    workspace.native_picker = Some(picker);
    assert!(!opens(&mut workspace), "a chooser is open");
    result.send(None).expect("cancel native chooser");
    workspace.poll_native_picker(&context);
    // An extraction runs beside the window and does not hold Settings
    // (#46).
    for cancel_requested in [false, true] {
        workspace.extraction.state = ExtractionState::Running {
            progress: None,
            cancel_requested,
        };
        assert!(opens(&mut workspace), "an extraction runs");
    }
    workspace.extraction.state = ExtractionState::Finished(Err(ArchiveError::Cancelled));
    assert!(opens(&mut workspace));
}

/// A window that holds the archive window closes before a question over it
/// opens, and the host hears of it one frame earlier.
#[test]
fn a_question_from_settings_opens_after_the_window_that_holds_the_archive_closed() {
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modal);
    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    let updates = workspace.take_form_updates(&context);
    assert!(
        matches!(
            updates.as_slice(),
            [(SETTINGS, FormUpdate::Show { modal: true, .. })]
        ),
        "{updates:?}"
    );
    assert!(workspace.modal_archive_alert_pending());
    assert!(
        workspace.take_form_updates(&context).is_empty(),
        "no change"
    );

    let reset = row(&mut workspace, "Settings", &context).key;
    workspace.apply_form_event(SETTINGS, FormEvent::Press { row: reset }, &context);
    assert!(workspace.reset_settings_dialog.is_none());
    assert_eq!(
        workspace.take_form_updates(&context),
        [(SETTINGS, FormUpdate::Close)]
    );
    assert!(workspace.reset_settings_dialog.is_none());
    assert!(workspace.take_form_updates(&context).is_empty());
    assert!(
        workspace.reset_settings_dialog.is_some(),
        "the host closed it"
    );

    // Beside the archive window, Settings stays.
    let mut workspace = hosted(FormHost::Modeless);
    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    let reset = row(&mut workspace, "Settings", &context).key;
    workspace.apply_form_event(SETTINGS, FormEvent::Press { row: reset }, &context);
    assert!(workspace.reset_settings_dialog.is_some());
    assert!(workspace.form_window_open(SETTINGS));
}

/// The control still shows what the user typed, so the window must hear
/// the settled text even when it is the text from before.
#[test]
fn a_window_hears_back_after_an_event_that_changed_nothing() {
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    let list = row(&mut workspace, "Not archives", &context).key;
    let edit = |text: &str| FormEvent::Edit {
        row: list,
        text: text.into(),
    };
    workspace.apply_form_event(SETTINGS, edit("docx xlsx"), &context);
    workspace.take_form_updates(&context);
    let settled = form(&mut workspace, SETTINGS, &context);

    workspace.apply_form_event(SETTINGS, edit("docx,, XLSX"), &context);
    // The count tells the window that this form knows its last text.
    assert_eq!(settled.edits, 1);
    let answer = Form {
        edits: 2,
        ..settled
    };
    assert_eq!(
        workspace.take_form_updates(&context),
        [(SETTINGS, FormUpdate::Update(answer))]
    );
    assert!(workspace.take_form_updates(&context).is_empty());
}

#[test]
fn a_window_opens_once_changes_comes_forward_and_reports_a_failure() {
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    workspace.dispatch_command(WorkspaceCommand::ShowActivity, &context);
    let shown: Vec<_> = workspace
        .take_form_updates(&context)
        .into_iter()
        .map(|(window, update)| {
            (
                window,
                matches!(update, FormUpdate::Show { modal: false, .. }),
            )
        })
        .collect();
    assert_eq!(shown, [(SETTINGS, true), (ACTIVITY, true)]);

    toggle(&mut workspace, "Use relative dates", true, &context);
    let updates = workspace.take_form_updates(&context);
    assert!(
        matches!(updates.as_slice(), [(SETTINGS, FormUpdate::Update(_))]),
        "{updates:?}"
    );
    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    assert_eq!(
        workspace.take_form_updates(&context),
        [(SETTINGS, FormUpdate::Activate)]
    );

    workspace.apply_form_event(ACTIVITY, FormEvent::Closed, &context);
    assert!(
        workspace.take_form_updates(&context).is_empty(),
        "the user closed it, so the host has nothing to close"
    );
    workspace.form_window_failed(SETTINGS, "no window", &context);
    assert_eq!(
        workspace.error.as_deref(),
        Some("Could not open Settings: no window")
    );
    assert!(!workspace.form_window_open(SETTINGS));
    crate::display::choose(SizeUnits::default(), false);
}

#[test]
fn the_toolbar_page_orders_hides_and_restores_the_buttons() {
    let fixture = Fixture::new(b"unused.txt");
    let settings = fixture.path.with_file_name("toolbar-settings.json");
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modal);
    workspace.load_settings(settings.clone(), &context);
    if cfg!(target_os = "macos") {
        // AppKit customizes the macOS toolbar.
        workspace.open_settings(Some(crate::SettingsPage::Toolbar));
        let titles = form(&mut workspace, SETTINGS, &context).pages;
        assert!(titles.iter().all(|page| page.title != "Toolbar"));
        return;
    }
    workspace.dispatch_command(WorkspaceCommand::OpenToolbarSettings, &context);
    let shown = form(&mut workspace, SETTINGS, &context);
    assert_eq!(shown.current().unwrap().title, "Toolbar");

    let buttons = row(&mut workspace, "Buttons", &context);
    let open = table(&buttons)
        .rows
        .iter()
        .find(|row| row.cells == ["Open"])
        .expect("Open has a button")
        .key;
    let files = table(&buttons).rows[0].key;
    workspace.apply_form_event(
        SETTINGS,
        FormEvent::Select {
            row: buttons.key,
            item: Some(open),
        },
        &context,
    );
    let buttons = row(&mut workspace, "Buttons", &context);
    press_button(&mut workspace, SETTINGS, &buttons, "Move Up", &context);
    workspace.apply_form_event(
        SETTINGS,
        FormEvent::Check {
            row: buttons.key,
            item: files,
            on: false,
        },
        &context,
    );
    choose(&mut workspace, "Button labels", 3, &context);
    let expected = [(ToolbarItem::Open, true), (ToolbarItem::Files, false)];
    assert_eq!(workspace.desktop_toolbar_layout.items()[..2], expected);
    drop(workspace);

    let mut workspace = hosted(FormHost::Modal);
    workspace.load_settings(settings, &context);
    assert_eq!(workspace.desktop_toolbar_layout.labels, ToolbarLabels::Text);
    assert_eq!(workspace.desktop_toolbar_layout.items()[..2], expected);
    workspace.dispatch_command(WorkspaceCommand::OpenToolbarSettings, &context);
    let buttons = row(&mut workspace, "Buttons", &context);
    let restore = "Restore Defaults";
    press_button(&mut workspace, SETTINGS, &buttons, restore, &context);
    assert_eq!(workspace.desktop_toolbar_layout, DesktopToolbar::default());
}

/// The keyboard's way to what dragging and the menu of a heading do (#51).
#[test]
fn the_columns_page_orders_hides_and_restores_the_columns() {
    use crate::columns::{Column, ColumnOrder};
    let fixture = Fixture::new(b"unused.txt");
    let settings = fixture.path.with_file_name("column-settings.json");
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modal);
    workspace.load_settings(settings.clone(), &context);
    workspace.open_settings(Some(crate::SettingsPage::Columns));
    let label = "Columns of the archive list";
    let columns = row(&mut workspace, label, &context);
    let name = &table(&columns).rows[0];
    assert_eq!(name.cells, ["Name"]);
    assert!(name.checked && !name.enabled);
    let name = name.key;
    let find = |title: &str| {
        table(&columns)
            .rows
            .iter()
            .find(|row| row.cells == [title])
            .expect("a column")
            .key
    };
    let (size, packed) = (find("Size"), find("Packed"));
    for (item, on) in [(name, false), (size, false), (packed, true)] {
        let event = FormEvent::Check {
            row: columns.key,
            item,
            on,
        };
        workspace.apply_form_event(SETTINGS, event, &context);
    }
    let select = FormEvent::Select {
        row: columns.key,
        item: Some(packed),
    };
    workspace.apply_form_event(SETTINGS, select, &context);
    // Packed follows Size on Windows and Kind on the other desktops.
    // Move it as far as the first position after the fixed Name column.
    let index = table(&columns)
        .rows
        .iter()
        .position(|row| row.key == packed)
        .unwrap();
    assert_eq!(index, if cfg!(windows) { 2 } else { 4 });
    for _ in 1..index {
        let columns = row(&mut workspace, label, &context);
        press_button(&mut workspace, SETTINGS, &columns, "Move Up", &context);
    }
    let columns = row(&mut workspace, label, &context);
    let up = &table(&columns).buttons[0];
    assert!(!up.enabled, "{up:?}");
    toggle(
        &mut workspace,
        "Fit the columns to their contents",
        false,
        &context,
    );
    let mut expected = vec![Column::Name, Column::Packed, Column::Modified];
    if !cfg!(windows) {
        expected.extend([Column::Kind, Column::Ratio]);
    }
    let shown = |workspace: &ArchiveWorkspace| {
        workspace
            .column_order
            .shown(workspace.column_mask)
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(&workspace), expected);
    drop(workspace);

    let mut workspace = hosted(FormHost::Modal);
    workspace.load_settings(settings, &context);
    assert_eq!(shown(&workspace), expected);
    assert!(!workspace.auto_size_columns);
    workspace.open_settings(Some(crate::SettingsPage::Columns));
    let columns = row(&mut workspace, label, &context);
    let restore = "Restore Defaults";
    press_button(&mut workspace, SETTINGS, &columns, restore, &context);
    assert_eq!(workspace.column_order, ColumnOrder::default());
    assert_eq!(workspace.column_mask, Column::initial_mask());
}

#[test]
fn the_encoding_row_reviews_the_names_of_the_archive_it_was_chosen_for() {
    let fixture = Fixture::new(b"unused");
    let original = stored_zip_entries(&[(b"S\x9bren.txt", b"legacy")]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    workspace.dispatch_command(WorkspaceCommand::OpenSettings, &context);
    assert!(
        !row(&mut workspace, "Filename encoding", &context).enabled,
        "there is no archive"
    );
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);

    let cp850 = 1 + FilenameEncoding::ALL
        .iter()
        .position(|encoding| *encoding == FilenameEncoding::Cp850)
        .unwrap();
    let selected =
        |workspace: &mut ArchiveWorkspace| match row(workspace, "Filename encoding", &context)
            .control
        {
            Control::Choice { selected, .. } => selected,
            other => panic!("{other:?}"),
        };
    choose(&mut workspace, "Filename encoding", cp850, &context);
    assert_eq!(selected(&mut workspace), cp850);
    assert_eq!(workspace.policy, FilenamePolicy::default(), "only a draft");

    // The draft belongs to the archive it was made for.
    workspace.generation += 1;
    assert_eq!(selected(&mut workspace), 0);
    workspace.generation -= 1;

    let review = row(&mut workspace, "Names in this encoding", &context).key;
    workspace.apply_form_event(SETTINGS, FormEvent::Press { row: review }, &context);
    assert!(workspace.filename_review.open);
    assert!(
        !workspace.form_window_open(SETTINGS),
        "the review is in the archive window"
    );
    assert_eq!(
        workspace.filename_review.choice.encoding,
        Some(FilenameEncoding::Cp850)
    );
    finish_job(&mut workspace);
    workspace.cancel_filename_review();
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn places_are_renamed_moved_and_removed() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    workspace.favorite_places = ["one", "two"]
        .map(|name| arcforge_core::settings::FavoritePlace {
            path: fixture.directory.join(name),
            label: name.into(),
        })
        .into();
    workspace.open_settings(Some(crate::SettingsPage::Places));
    let names = |workspace: &ArchiveWorkspace| -> Vec<String> {
        let places = workspace.favorite_places.iter();
        places.map(|place| place.label.clone()).collect()
    };
    let places = row(&mut workspace, "Folders in Files", &context);
    assert!(!row(&mut workspace, "Name in Files", &context).enabled);
    let select = FormEvent::Select {
        row: places.key,
        item: Some(table(&places).rows[1].key),
    };
    workspace.apply_form_event(SETTINGS, select, &context);
    let name = row(&mut workspace, "Name in Files", &context);
    assert!(name.enabled);
    for (text, expected) in [("  Work ", "Work"), ("   ", "Work"), ("two", "two")] {
        let event = FormEvent::Edit {
            row: name.key,
            text: text.into(),
        };
        workspace.apply_form_event(SETTINGS, event, &context);
        assert_eq!(names(&workspace), ["one", expected]);
    }
    let places = row(&mut workspace, "Folders in Files", &context);
    press_button(&mut workspace, SETTINGS, &places, "Move Up", &context);
    assert_eq!(names(&workspace), ["two", "one"]);
    let places = row(&mut workspace, "Folders in Files", &context);
    assert_eq!(
        table(&places).selected,
        Some(0),
        "the selection moves along"
    );
    press_button(&mut workspace, SETTINGS, &places, "Remove", &context);
    assert_eq!(names(&workspace), ["one"]);
}

/// The Files pane stays usable beside Settings, so a folder can go away
/// between the selection and what the user does with it.
#[test]
fn an_action_on_a_folder_never_reaches_the_one_that_took_its_position() {
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    let place = |name: &str| arcforge_core::settings::FavoritePlace {
        path: std::path::Path::new("/folders").join(name),
        label: name.into(),
    };
    workspace.favorite_places = ["one", "two", "three"].map(place).into();
    workspace.open_settings(Some(crate::SettingsPage::Places));
    let places = row(&mut workspace, "Folders in Files", &context);
    let two = table(&places).rows[1].key;
    let name = row(&mut workspace, "Name in Files", &context).key;
    let select = FormEvent::Select {
        row: places.key,
        item: Some(two),
    };
    workspace.apply_form_event(SETTINGS, select, &context);
    workspace.favorite_places.remove(1);
    for event in [
        FormEvent::Edit {
            row: name,
            text: "renamed".into(),
        },
        FormEvent::TableButton {
            row: places.key,
            button: table(&places)
                .buttons
                .iter()
                .find(|button| button.title == "Remove")
                .unwrap()
                .key,
            item: Some(two),
        },
    ] {
        workspace.apply_form_event(SETTINGS, event, &context);
    }
    let left: Vec<&str> = workspace
        .favorite_places
        .iter()
        .map(|place| place.label.as_str())
        .collect();
    assert_eq!(left, ["one", "three"]);
}

/// The folder panel belongs to Settings where it stays open beside the
/// archive window. Elsewhere Settings closes and returns after the panel.
#[test]
fn adding_a_folder_asks_over_the_window_that_stays() {
    let context = egui::Context::default();
    for (host, asking) in [
        (FormHost::Modeless, Some(SETTINGS)),
        (FormHost::Modal, None),
        (FormHost::Drawn, None),
    ] {
        let mut workspace = hosted(host);
        workspace.filesystem = Some(crate::FilesystemBrowser::new(context.clone()).unwrap());
        workspace.open_settings(Some(crate::SettingsPage::Places));
        let places = row(&mut workspace, "Folders in Files", &context);
        press_button(&mut workspace, SETTINGS, &places, "Add…", &context);
        assert_eq!(
            workspace.native_picker_request,
            Some(crate::NativePickerPurpose::Favorite)
        );
        assert_eq!(workspace.question_window(), asking, "{host:?}");
        assert_eq!(
            workspace.form_window_open(SETTINGS),
            host != FormHost::Modal,
            "{host:?}"
        );
        workspace.native_picker_request = None;
        workspace.take_form_updates(&context);
        assert!(workspace.form_window_open(SETTINGS), "{host:?}");
    }
}

/// An application list with a fixed default for each type.
struct FakeApplications {
    changed: Arc<Mutex<Vec<String>>>,
    /// The names that the user keeps for the other application.
    refused: &'static [&'static str],
}

impl Applications for FakeApplications {
    fn archive_icon_picker(&self) -> Option<&'static crate::ArchiveIconPicker> {
        static PICKER: crate::ArchiveIconPicker = crate::ArchiveIconPicker::new(|choice| {
            assert_eq!(
                std::thread::current().name(),
                Some("arcforge-archive-icons")
            );
            Ok(choice.or(Some(crate::ArchiveIconStyle::Documents)))
        });
        Some(&PICKER)
    }

    fn list(&self, name: &str, _icon_pixels: Option<u16>) -> Result<Vec<Application>, String> {
        let ours = name.ends_with(".7z") || self.changed.lock().unwrap().iter().any(|n| n == name);
        let application = |id: &str, default| Application {
            id: id.into(),
            name: id.into(),
            default,
            #[cfg(windows)]
            windows_icon: None,
        };
        if name.ends_with(".rar") {
            return Err("no list".into());
        }
        // macOS has no type for it, so nothing opens it by default.
        if name.ends_with(".tb2") {
            return Ok(vec![application("Other Unpacker", false)]);
        }
        Ok(vec![
            application("ArcForge", ours),
            application("Other Unpacker", !ours),
        ])
    }

    fn open(&self, _: &Path, _: &str, _: &Application) -> Result<(), String> {
        Err("not in this test".into())
    }

    fn chooser(&self, _: AlertParent) -> Option<crate::ChooserFuture> {
        None
    }

    fn is_arcforge(&self, application: &Application) -> bool {
        application.id == "ArcForge"
    }

    fn default_change(&self) -> DefaultChange {
        DefaultChange::Direct
    }

    fn make_default(&self, names: &[String]) -> Result<(), String> {
        let refused = |name: &String| self.refused.contains(&name.as_str());
        let allowed = names.iter().filter(|name| !refused(name)).cloned();
        self.changed.lock().unwrap().extend(allowed);
        if names.iter().any(refused) {
            return Err("you declined".into());
        }
        Ok(())
    }
}

/// Ask for the Formats page until the system has named the applications.
fn settled_formats(workspace: &mut ArchiveWorkspace, context: &egui::Context) -> Row {
    let started = std::time::Instant::now();
    loop {
        workspace.poll_open_with(context);
        let formats = row(workspace, "Formats", context);
        // The button asks about every extension of the selected format, not
        // only the first one the table shows, so wait for all of them.
        let waits = workspace
            .open_with
            .as_ref()
            .is_some_and(crate::open_with::OpenWith::looks_up);
        if !waits && !workspace.default_change_runs() {
            return formats;
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(60));
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn formats_come_from_the_support_records_and_the_default_application_from_the_system() {
    use arcforge_core::archive::support::{SupportOperation, support_report};

    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    let changed = Arc::new(Mutex::new(Vec::new()));
    workspace.set_applications(Arc::new(FakeApplications {
        changed: changed.clone(),
        refused: &[],
    }));
    workspace.open_settings(Some(crate::SettingsPage::Formats));
    let formats = settled_formats(&mut workspace, &context);
    let shown = table(&formats);
    let report = support_report();
    let find = |label: &str| {
        shown
            .rows
            .iter()
            .find(|row| row.cells[0] == label)
            .unwrap_or_else(|| panic!("no {label}"))
    };
    for format in &report.formats {
        let offered = SupportOperation::ALL
            .iter()
            .any(|operation| format.record.status(*operation).offered());
        let listed = shown
            .rows
            .iter()
            .any(|row| row.cells[0] == format.record.label);
        assert_eq!(listed, offered, "{}", format.record.label);
    }
    assert_eq!(find("ZIP").cells[1], ".zip");
    assert!(find("ZIP").cells[2].starts_with("Extract, create, edit"));
    assert_eq!(find("ZIP").cells[3], "Other Unpacker");
    assert_eq!(find("7z").cells[3], "ArcForge");
    assert_eq!(find("RAR").cells[3], "Unknown");

    // The filters narrow the same list.
    let creates = shown.filters.iter().position(|title| title == "Can create");
    for (filter, only) in [(creates, None), (Some(3), Some("7z"))] {
        let event = FormEvent::Filter {
            row: formats.key,
            filter: filter.unwrap(),
        };
        workspace.apply_form_event(SETTINGS, event, &context);
        let narrowed = settled_formats(&mut workspace, &context);
        let rows = &table(&narrowed).rows;
        match only {
            Some(only) => assert!(
                !rows.is_empty() && rows.iter().all(|row| row.cells[0].starts_with(only)),
                "{rows:?}"
            ),
            None => assert!(rows.iter().all(|row| row.cells[2].contains("create"))),
        }
    }
    let event = FormEvent::Filter {
        row: formats.key,
        filter: 0,
    };
    workspace.apply_form_event(SETTINGS, event, &context);

    let zip = find("ZIP").key;
    assert!(find("ZIP").detail.is_empty(), "only the selection has one");
    let select = FormEvent::Select {
        row: formats.key,
        item: Some(zip),
    };
    workspace.apply_form_event(SETTINGS, select, &context);
    let formats = settled_formats(&mut workspace, &context);
    let detail = &table(&formats).selection().unwrap().detail;
    assert!(detail.contains("Provider: zip-rs"), "{detail}");
    assert!(detail.contains("part of ArcForge"), "{detail}");
    press_button(
        &mut workspace,
        SETTINGS,
        &formats,
        "Always Open with ArcForge",
        &context,
    );
    let formats = settled_formats(&mut workspace, &context);
    assert_eq!(*changed.lock().unwrap(), ["archive.zip"]);
    let key = formats.key;
    let formats = table(&formats);
    assert_eq!(formats.selection().unwrap().cells[3], "ArcForge");
    assert!(
        !formats.buttons[0].enabled,
        "ArcForge already opens every ZIP"
    );

    // An extension the system has no type for does not keep the button on.
    let tar = report
        .formats
        .iter()
        .find(|format| format.record.extensions.contains(&"tb2"))
        .expect("a format with the extension");
    let extensions = tar.record.extensions;
    let row = formats
        .rows
        .iter()
        .find(|row| row.cells[0] == tar.record.label);
    let select = FormEvent::Select {
        row: key,
        item: Some(row.expect("its row").key),
    };
    workspace.apply_form_event(SETTINGS, select, &context);
    for opens in [false, true] {
        let formats = settled_formats(&mut workspace, &context);
        assert_eq!(table(&formats).buttons[0].enabled, !opens);
        let names = extensions.iter().filter(|extension| **extension != "tb2");
        let names = names.map(|extension| format!("archive.{extension}"));
        changed.lock().unwrap().extend(names);
        workspace.open_with.as_mut().unwrap().forget_lists();
    }
}

/// APK, XAPK, APKS and APKM files open as the ZIP in them (#1053).
#[test]
fn android_packages_have_a_row_and_can_always_open_with_arcforge() {
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    let changed = Arc::new(Mutex::new(Vec::new()));
    workspace.set_applications(Arc::new(FakeApplications {
        changed: changed.clone(),
        refused: &[],
    }));
    workspace.open_settings(Some(crate::SettingsPage::Formats));
    let formats = settled_formats(&mut workspace, &context);
    let rows = &table(&formats).rows;
    let position = rows
        .iter()
        .position(|row| row.cells[0] == "Android package")
        .expect("its row");
    assert_eq!(rows[position - 1].cells[0], "ZIP");
    let packages = &rows[position];
    assert_eq!(packages.cells[1], ".apk, .xapk, .apks, .apkm");
    assert!(
        packages.cells[2].starts_with("Extract, edit"),
        "{}",
        packages.cells[2]
    );
    let select = FormEvent::Select {
        row: formats.key,
        item: Some(packages.key),
    };
    workspace.apply_form_event(SETTINGS, select, &context);
    let formats = settled_formats(&mut workspace, &context);
    let detail = &table(&formats).selection().unwrap().detail;
    assert!(
        detail.contains("does not install packages or check their signatures"),
        "{detail}"
    );
    press_button(
        &mut workspace,
        SETTINGS,
        &formats,
        "Always Open with ArcForge",
        &context,
    );
    let formats = settled_formats(&mut workspace, &context);
    assert_eq!(
        *changed.lock().unwrap(),
        [
            "archive.apk",
            "archive.xapk",
            "archive.apks",
            "archive.apkm"
        ]
    );
    let formats = table(&formats);
    assert_eq!(formats.selection().unwrap().cells[3], "ArcForge");
    assert!(!formats.buttons[0].enabled);
}

/// The names of the formats on screen, in their order.
fn names(row: &Row) -> Vec<String> {
    let table = table(row);
    let text = &table.search.as_ref().expect("its search field").text;
    let shown = table.matching(text).into_iter();
    shown.map(|at| table.rows[at].cells[0].clone()).collect()
}

#[test]
fn formats_are_sorted_and_searched_and_the_selected_one_stays() {
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    workspace.set_applications(Arc::new(FakeApplications {
        changed: Arc::default(),
        refused: &[],
    }));
    workspace.open_settings(Some(crate::SettingsPage::Formats));
    let formats = settled_formats(&mut workspace, &context);
    let key = formats.key;
    let first = names(&formats);
    assert_eq!(
        first,
        table(&formats)
            .rows
            .iter()
            .map(|row| row.cells[0].clone())
            .collect::<Vec<_>>(),
        "the first order is the one of the support records"
    );
    let zip = table(&formats)
        .rows
        .iter()
        .find(|row| row.cells[0] == "ZIP")
        .unwrap()
        .key;
    let mut send = |event| {
        workspace.apply_form_event(SETTINGS, event, &context);
        settled_formats(&mut workspace, &context)
    };
    send(FormEvent::Select {
        row: key,
        item: Some(zip),
    });

    // A click on a title sorts, and the selected format moves with its row.
    let order = table(&formats).order_after_click(1);
    let formats = send(FormEvent::Sort { row: key, order });
    let sorted = names(&formats);
    assert_ne!(sorted, first);
    let shown = table(&formats);
    assert_eq!(shown.order, Some(order));
    let selected = shown.selection().expect("ZIP is still selected");
    assert_eq!(selected.key, zip);
    assert!(selected.detail.starts_with("ZIP"), "{}", selected.detail);
    let last = shown.matching("").pop().unwrap();
    assert_eq!(
        shown.rows[last].cells[1], "",
        "a format without an extension is last"
    );
    let formats = send(FormEvent::Sort {
        row: key,
        order: shown.order_after_click(1),
    });
    let shown = table(&formats);
    let last = shown.matching("").pop().unwrap();
    assert_eq!(shown.rows[last].cells[1], "", "in both directions");
    assert_ne!(names(&formats), sorted);

    // The search reads every extension, with and without its dot, and the
    // other names, and works together with the buttons over the list.
    let mut search = |text: &str| {
        send(FormEvent::Search {
            row: key,
            text: text.into(),
        })
    };
    let found = search("xz");
    let xz: String = "XZ stream".into();
    assert!(names(&found).contains(&xz), "{:?}", names(&found));
    assert_eq!(names(&found), names(&search(".xz")));
    assert_eq!(table(&found).selected, None, "ZIP is hidden");
    assert!(
        !table(&found).buttons[0].enabled,
        "nothing is selected to change"
    );
    let applications = names(&search("other unpacker"));
    assert!(applications.contains(&"ZIP".into()), "{applications:?}");

    // Without the search the selected format and its text are back.
    let formats = search("");
    assert_eq!(table(&formats).selection().unwrap().key, zip);
    assert!(table(&formats).buttons[0].enabled);

    // Another page and back keep both.
    search("xz");
    let general = FormEvent::Page(0);
    workspace.apply_form_event(SETTINGS, general, &context);
    let formats = settled_formats(&mut workspace, &context);
    assert_eq!(table(&formats).search.as_ref().unwrap().text, "xz");
    assert!(table(&formats).order.unwrap().descending);
}

#[test]
fn a_filter_that_hides_the_selected_format_clears_its_details() {
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    workspace.set_applications(Arc::new(FakeApplications {
        changed: Arc::default(),
        refused: &[],
    }));
    workspace.open_settings(Some(crate::SettingsPage::Formats));
    let formats = settled_formats(&mut workspace, &context);
    let key = formats.key;
    let zip = table(&formats)
        .rows
        .iter()
        .find(|row| row.cells[0] == "ZIP")
        .unwrap()
        .key;
    for event in [
        FormEvent::Select {
            row: key,
            item: Some(zip),
        },
        // Opened by ArcForge, which ZIP is not here.
        FormEvent::Filter {
            row: key,
            filter: 3,
        },
    ] {
        workspace.apply_form_event(SETTINGS, event, &context);
    }
    let formats = settled_formats(&mut workspace, &context);
    assert_eq!(table(&formats).selected, None);
    assert!(!table(&formats).buttons[0].enabled);
    let all = FormEvent::Filter {
        row: key,
        filter: 0,
    };
    workspace.apply_form_event(SETTINGS, all, &context);
    let formats = settled_formats(&mut workspace, &context);
    assert_eq!(table(&formats).selection().unwrap().key, zip);
}

#[test]
fn a_refused_default_application_leaves_the_list_and_says_why() {
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    workspace.set_applications(Arc::new(FakeApplications {
        changed: Arc::default(),
        refused: &["archive.zip"],
    }));
    workspace.open_settings(Some(crate::SettingsPage::Formats));
    let formats = settled_formats(&mut workspace, &context);
    let zip = table(&formats)
        .rows
        .iter()
        .find(|row| row.cells[0] == "ZIP")
        .unwrap()
        .key;
    let select = FormEvent::Select {
        row: formats.key,
        item: Some(zip),
    };
    workspace.apply_form_event(SETTINGS, select, &context);
    let formats = settled_formats(&mut workspace, &context);
    press_button(
        &mut workspace,
        SETTINGS,
        &formats,
        "Always Open with ArcForge",
        &context,
    );
    let formats = settled_formats(&mut workspace, &context);
    assert_eq!(
        formats.detail,
        "The default application was not changed: you declined"
    );
    assert_eq!(
        table(&formats).selection().unwrap().cells[3],
        "Other Unpacker"
    );
}

#[test]
fn a_default_application_changed_for_some_types_names_the_others() {
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    workspace.set_applications(Arc::new(FakeApplications {
        changed: Arc::default(),
        refused: &["archive.tgz", "archive.txz"],
    }));
    workspace.open_settings(Some(crate::SettingsPage::Formats));
    let formats = settled_formats(&mut workspace, &context);
    let tar = table(&formats)
        .rows
        .iter()
        .find(|row| row.cells[1].starts_with(".tar, .tgz"))
        .unwrap()
        .key;
    let select = FormEvent::Select {
        row: formats.key,
        item: Some(tar),
    };
    workspace.apply_form_event(SETTINGS, select, &context);
    let formats = settled_formats(&mut workspace, &context);
    press_button(
        &mut workspace,
        SETTINGS,
        &formats,
        "Always Open with ArcForge",
        &context,
    );
    let formats = settled_formats(&mut workspace, &context);
    assert_eq!(
        formats.detail,
        "Another application still opens .tgz, .txz: you declined"
    );
    let formats = table(&formats);
    assert_eq!(formats.selection().unwrap().cells[3], "ArcForge");
    assert!(formats.buttons[0].enabled, "two types are left");
}

#[test]
fn settings_follow_the_session_and_both_names_run_the_same_command() {
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Nix);
    let mut workspace = hosted(FormHost::Modal);
    let expected = if !cfg!(target_os = "linux") {
        ("File", "Settings…")
    } else if crate::kdialog::on_plasma() {
        ("Settings", "Configure ArcForge…")
    } else {
        ("Edit", "Preferences…")
    };
    let commands = crate::forms::find_commands(&workspace.desktop_menus());
    let mut settings = commands
        .iter()
        .filter(|found| found.command == MenuCommand::Workspace(WorkspaceCommand::OpenSettings));
    let entry = settings.next().expect("Settings is in the menu bar");
    assert!(settings.next().is_none(), "only one Settings action");
    assert_eq!((entry.menu.as_str(), entry.title.as_str()), expected);
    assert_eq!(entry.shortcut.unwrap().logical_key, egui::Key::Comma);

    workspace.dispatch_command(WorkspaceCommand::FindCommand, &context);
    let shown = form(&mut workspace, COMMANDS, &context);
    let table = only_table(&shown);
    for query in ["settings", "preferences"] {
        assert!(
            table.matching(query).iter().any(|&i| {
                let row = &table.rows[i];
                row.key == entry.key && row.enabled && row.cells[2] == "Ctrl+,"
            }),
            "{query} finds the enabled command and shortcut"
        );
    }
    workspace.take_form_updates(&context);
    workspace.apply_form_event(
        COMMANDS,
        FormEvent::TableButton {
            row: shown.pages[0].rows[0].key,
            button: shown.accept.as_ref().unwrap().button,
            item: Some(entry.key),
        },
        &context,
    );
    assert_eq!(
        workspace.take_form_updates(&context),
        [(COMMANDS, FormUpdate::Close)]
    );
    workspace.take_form_updates(&context);
    assert!(workspace.form_window_open(SETTINGS));
}

#[test]
fn the_command_list_has_every_command_of_the_menus_and_runs_one() {
    let context = egui::Context::default();
    // The list is for Windows and Linux. With macOS's names for the keys
    // egui looks for symbols in the fonts, which need a frame.
    context.set_os(egui::os::OperatingSystem::Nix);
    let mut workspace = hosted(FormHost::Modal);
    let menus = workspace.desktop_menus();
    let listed = crate::forms::find_commands(&menus);
    fn items(entries: &[MenuEntry]) -> usize {
        entries
            .iter()
            .map(|entry| match entry {
                MenuEntry::Item { .. } => 1,
                MenuEntry::Submenu { entries, .. } => items(entries),
                MenuEntry::Separator => 0,
            })
            .sum()
    }
    assert_eq!(listed.len(), items(&menus));
    let keys: HashSet<u32> = listed.iter().map(|found| found.key).collect();
    assert_eq!(keys.len(), listed.len(), "every command has its own key");

    workspace.dispatch_command(WorkspaceCommand::FindCommand, &context);
    let shown = form(&mut workspace, COMMANDS, &context);
    let commands = only_table(&shown);
    let enabled = |title: &str| {
        commands
            .rows
            .iter()
            .find(|row| row.cells[0] == platform_case(title))
            .unwrap_or_else(|| panic!("no {title}"))
            .enabled
    };
    assert!(
        enabled("New Archive…"),
        "the list shows the menus without itself over the window"
    );
    assert!(!enabled("Save"), "there is no archive");
    let found = |query: &str| -> Vec<&str> {
        commands
            .matching(query)
            .into_iter()
            .map(|index| commands.rows[index].cells[0].as_str())
            .collect()
    };
    let all = platform_case("Extract All…");
    assert!(found("unzip").contains(&all.as_str()), "a synonym");
    assert!(
        found("archive extract all").contains(&all.as_str()),
        "a menu"
    );

    let activity = commands
        .rows
        .iter()
        .find(|row| row.cells[0] == "Activity")
        .expect("Activity is a command")
        .key;
    let run = FormEvent::TableButton {
        row: shown.pages[0].rows[0].key,
        button: shown.accept.as_ref().unwrap().button,
        item: Some(activity),
    };
    workspace.take_form_updates(&context);
    workspace.apply_form_event(COMMANDS, run, &context);
    assert!(!workspace.form_window_open(COMMANDS));
    assert_eq!(
        workspace.take_form_updates(&context),
        [(COMMANDS, FormUpdate::Close)]
    );
    workspace.take_form_updates(&context);
    assert!(workspace.form_window_open(ACTIVITY), "the command ran");
}

#[test]
fn explorer_archive_icons_switch_back_without_changing_the_default_app() {
    use std::time::{Duration, Instant};
    const ICONS: &str = "File Explorer icons";
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modeless);
    let changed = Arc::new(Mutex::new(Vec::new()));
    workspace.set_applications(Arc::new(FakeApplications {
        changed: changed.clone(),
        refused: &[],
    }));
    workspace.open_settings(Some(crate::SettingsPage::Formats));
    let current = |workspace: &mut ArchiveWorkspace| {
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            let item = row(workspace, ICONS, &context);
            if item.enabled {
                let Control::Choice { options, selected } = item.control else {
                    panic!("expected a menu")
                };
                assert_eq!(options, ["Documents", "Zipped folders"]);
                use crate::ArchiveIconStyle::{Documents, ZippedFolders};
                assert_eq!(item.icon_choices.unwrap(), [Documents, ZippedFolders]);
                return selected;
            }
            assert!(Instant::now() < until, "{}", item.detail);
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    assert_eq!(current(&mut workspace), 0);
    for pick in [1, 0] {
        choose(&mut workspace, ICONS, pick, &context);
        assert_eq!(current(&mut workspace), pick);
    }
    assert!(changed.lock().unwrap().is_empty());
}

#[test]
fn windows_pane_settings_uses_the_same_form_and_keeps_the_archive() {
    let fixture = Fixture::new(b"kept.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    workspace.set_form_host(FormHost::Modal);
    workspace.selected_entries.insert(0);
    workspace.open_settings(None);
    assert!(
        workspace.take_form_updates(&context).is_empty(),
        "Settings stays in the archive window"
    );
    let screen = frame(&mut workspace);
    assert!(
        screen.contains("Back to archive") && screen.contains("Settings"),
        "{screen}"
    );
    assert!(!screen.contains("kept.txt"));
    let escape = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1100., 700.),
        4,
        vec![escape],
    );
    assert!(!workspace.form_window_open(SETTINGS));
    assert!(workspace.selected_entries.contains(&0));
    assert!(frame(&mut workspace).contains("kept.txt"));
}

#[test]
fn windows_unreadable_settings_keep_activity_private_and_block_reset() {
    let fixture = Fixture::new(b"kept.txt");
    let path = fixture.path.with_file_name("settings.json");
    fs::write(&path, b"{").unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    workspace.set_form_host(FormHost::Modal);
    workspace.load_settings(path.clone(), &context);
    workspace.open_settings(Some(crate::SettingsPage::Advanced));
    let screen = frame(&mut workspace);
    assert!(
        screen.contains("Retry") && screen.contains("Open settings file location"),
        "{screen}"
    );
    assert!(!row(&mut workspace, "Settings", &context).enabled);
    workspace.dispatch_command(WorkspaceCommand::ResetWorkspaceSettings, &context);
    assert!(workspace.reset_settings_dialog.is_none());
    assert_eq!(workspace.activity.retention(), ActivityRetention::Session);
    assert_eq!(fs::read(path).unwrap(), b"{");
}

#[test]
fn windows_unreadable_settings_retry_stays_on_the_page_until_the_file_is_repaired() {
    fn retry(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
        workspace.retry_settings(context);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while matches!(
            workspace.settings_recovery,
            Some(crate::preferences::SettingsRecovery::Reading(_))
        ) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
            workspace.poll_settings(context);
        }
    }

    let fixture = Fixture::new(b"kept.txt");
    let path = fixture.path.with_file_name("settings.json");
    fs::write(&path, b"{").unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    workspace.set_form_host(FormHost::Modal);
    workspace.selected_entries.insert(0);
    workspace.load_settings(path.clone(), &context);
    workspace.open_settings(Some(crate::SettingsPage::Advanced));
    let page = form(&mut workspace, SETTINGS, &context).page;
    retry(&mut workspace, &context);
    assert!(frame(&mut workspace).contains("still cannot read"));
    assert_eq!(fs::read(&path).unwrap(), b"{");
    assert_eq!(workspace.activity.retention(), ActivityRetention::Session);

    let repaired = br#"{"appearance":"dark"}"#;
    fs::write(&path, repaired).unwrap();
    // A settings change before Retry must not modify the repaired file.
    workspace.set_appearance(arcforge_core::settings::Appearance::Light, &context);
    assert!(workspace.settings_saver.is_none());
    retry(&mut workspace, &context);
    assert_eq!(fs::read(&path).unwrap(), repaired);
    assert_eq!(
        workspace.appearance(),
        arcforge_core::settings::Appearance::Dark
    );
    assert_eq!(workspace.activity.retention(), ActivityRetention::default());
    assert_eq!(form(&mut workspace, SETTINGS, &context).page, page);
    assert!(row(&mut workspace, "Settings", &context).enabled);
    assert!(!frame(&mut workspace).contains("Open settings file location"));
    assert!(workspace.selected_entries.contains(&0));
}

#[test]
fn windows_reset_confirmation_returns_to_advanced_after_cancel() {
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modal);
    workspace.windows_workspace = true;
    workspace.open_settings(Some(crate::SettingsPage::Advanced));
    let page = form(&mut workspace, SETTINGS, &context).page;
    let reset = row(&mut workspace, "Settings", &context).key;
    workspace.apply_form_event(SETTINGS, FormEvent::Press { row: reset }, &context);
    workspace.take_form_updates(&context);
    assert!(workspace.reset_settings_dialog.is_some());
    assert!(!workspace.form_window_open(SETTINGS));
    workspace.reset_settings_dialog = None;
    workspace.take_form_updates(&context);
    assert_eq!(form(&mut workspace, SETTINGS, &context).page, page);
}

#[test]
fn windows_forget_all_confirmation_returns_to_passwords_after_cancel() {
    use arcforge_core::archive::credentials::{MemoryStore, RememberedPasswords, StoreKind};
    let context = egui::Context::default();
    let mut workspace = hosted(FormHost::Modal);
    workspace.windows_workspace = true;
    workspace.set_credential_store(RememberedPasswords::new(std::sync::Arc::new(
        MemoryStore::new(StoreKind::CredentialManager),
    )));
    workspace.open_settings(Some(crate::SettingsPage::Passwords));
    let page = form(&mut workspace, SETTINGS, &context).page;
    let forget = row(&mut workspace, "Remembered passwords", &context).key;
    workspace.apply_form_event(SETTINGS, FormEvent::Press { row: forget }, &context);
    workspace.take_form_updates(&context);
    assert!(workspace.forget_all_dialog.is_some());
    assert!(!workspace.form_window_open(SETTINGS));
    workspace.forget_all_dialog = None;
    workspace.take_form_updates(&context);
    assert_eq!(form(&mut workspace, SETTINGS, &context).page, page);
}
