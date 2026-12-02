//! Open With (#163): the platform's applications for a file in the row
//! menu, and its chooser, with the same temporary copy as Open in Default
//! App.

use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use super::*;
use crate::open_with::{Application, Applications, Chooser, OTHER, TITLE};
use crate::row_menu::{MenuCommand, MenuEntry};

/// An application's id and the bytes it was handed.
type Opened = (String, Vec<u8>);

/// Applications as a platform would report them, recording what it was
/// asked to open.
#[derive(Default)]
struct FakeApplications {
    list: Option<Result<Vec<Application>, String>>,
    /// Holds back a list until the test lets it through.
    gate: Mutex<Option<mpsc::Receiver<()>>>,
    opened: Arc<Mutex<Vec<Opened>>>,
    chosen: Arc<Mutex<Vec<Vec<u8>>>>,
    chooser: bool,
}

impl Applications for FakeApplications {
    fn list(&self, _name: &str) -> Result<Vec<Application>, String> {
        if let Some(gate) = self.gate.lock().unwrap().as_ref() {
            let _ = gate.recv();
        }
        self.list.clone().unwrap_or_else(|| Ok(Vec::new()))
    }

    fn open(&self, path: &Path, _: &str, application: &Application) -> Result<(), String> {
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        self.opened
            .lock()
            .unwrap()
            .push((application.id.clone(), bytes));
        Ok(())
    }

    fn chooser(&self, _parent: Option<raw_window_handle::RawWindowHandle>) -> Option<Chooser> {
        let chosen = self.chosen.clone();
        self.chooser.then(|| {
            Box::new(move |path: &Path| {
                let bytes = fs::read(path).map_err(|error| error.to_string())?;
                chosen.lock().unwrap().push(bytes);
                Ok(())
            }) as Chooser
        })
    }

    fn has_chooser(&self) -> bool {
        self.chooser
    }
}

fn editor(default: bool) -> Application {
    Application {
        id: if default {
            "/apps/TextEdit"
        } else {
            "/apps/Zed"
        }
        .into(),
        name: if default { "TextEdit" } else { "Zed" }.into(),
        default,
        #[cfg(windows)]
        windows_icon: None,
    }
}

fn titles(entries: &[MenuEntry]) -> Vec<&str> {
    entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Item { title, .. } | MenuEntry::Submenu { title, .. } => title.as_str(),
            MenuEntry::Separator => "-",
        })
        .collect()
}

/// The workspace with notes.txt selected and `applications` offered.
fn workspace_with(
    fixture: &Fixture,
    context: &egui::Context,
    applications: Option<Arc<dyn Applications>>,
) -> ArchiveWorkspace {
    let mut workspace = moving_workspace(fixture, context);
    if let Some(applications) = applications {
        workspace.set_applications(applications);
    }
    workspace.set_native_context_menus(true);
    let size = egui::vec2(1300.0, 780.0);
    native_workspace_frame(context, &mut workspace, size, 0, vec![]);
    let notes = workspace
        .rows
        .iter()
        .position(|row| {
            row_key(workspace.document.as_ref().unwrap(), *row)
                == RowKey::Entry(notes_id(&workspace))
        })
        .unwrap();
    workspace.select_row(notes, egui::Modifiers::NONE);
    workspace
}

fn notes_id(workspace: &ArchiveWorkspace) -> EntryId {
    let document = workspace.document.as_ref().unwrap();
    document
        .snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == "notes.txt")
        .unwrap()
        .id
}

fn open_row_menu(workspace: &mut ArchiveWorkspace) {
    let document = workspace.document.clone().unwrap();
    let row = RowKey::Entry(notes_id(workspace));
    let entries = workspace.row_menu(&document, &row);
    workspace.open_context_menu(entries, egui::pos2(300.0, 300.0));
}

/// Wait for a native menu that waits for its list.
fn take_menu(workspace: &mut ArchiveWorkspace, context: &egui::Context) -> ContextMenu {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        workspace.poll_open_with(context);
        if let Some(menu) = workspace.take_context_menu() {
            return menu;
        }
        assert!(Instant::now() < deadline, "the menu never opened");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn submenu(menu: &ContextMenu) -> &[MenuEntry] {
    menu.entries
        .iter()
        .find_map(|entry| match entry {
            MenuEntry::Submenu { title, entries, .. } if title == TITLE => Some(entries.as_slice()),
            _ => None,
        })
        .expect("an Open With submenu")
}

#[test]
fn without_the_platforms_applications_there_is_no_open_with() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with(&fixture, &context, None);
    open_row_menu(&mut workspace);
    let menu = workspace.take_context_menu().unwrap();
    assert!(!titles(&menu.entries).contains(&TITLE));
}

#[test]
fn open_with_lists_the_default_first_below_open_and_opens_the_temporary_copy() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let applications = Arc::new(FakeApplications {
        list: Some(Ok(vec![editor(false), editor(true)])),
        chooser: true,
        ..FakeApplications::default()
    });
    let opened = applications.opened.clone();
    let mut workspace = workspace_with(&fixture, &context, Some(applications));
    open_row_menu(&mut workspace);
    let menu = take_menu(&mut workspace, &context);
    let top = titles(&menu.entries);
    let open = top
        .iter()
        .position(|title| *title == "Open in Default App")
        .unwrap();
    assert_eq!(top[open + 1], TITLE, "Open With follows Open");
    let default = if cfg!(windows) {
        "TextEdit"
    } else {
        "TextEdit (default)"
    };
    assert_eq!(titles(submenu(&menu)), [default, "-", "Zed", "-", OTHER]);

    // Choose Zed, the third line of the submenu.
    let zed = menu
        .entries
        .iter()
        .take(open + 1)
        .map(|entry| match entry {
            MenuEntry::Submenu { entries, .. } => 1 + entries.len(),
            _ => 1,
        })
        .sum::<usize>()
        + 1
        + 2;
    assert!(matches!(
        menu.entry(zed),
        Some(MenuEntry::Item { command: MenuCommand::OpenWith { application, .. }, .. })
            if application.name == "Zed"
    ));
    workspace.answer_context_menu(Some(zed), &context);
    finish_job(&mut workspace);
    assert_eq!(
        opened.lock().unwrap().as_slice(),
        [("/apps/Zed".to_owned(), b"notes".to_vec())]
    );
    assert_eq!(workspace.status, "Opened notes.txt in Zed · Temporary copy");
    assert_eq!(workspace.opened_files.len(), 1, "the copy is kept");
}

#[test]
fn a_native_menu_waits_briefly_for_a_list_and_then_opens_without_it() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (release, gate) = mpsc::channel();
    let applications = Arc::new(FakeApplications {
        list: Some(Ok(vec![editor(true)])),
        gate: Mutex::new(Some(gate)),
        ..FakeApplications::default()
    });
    let mut workspace = workspace_with(&fixture, &context, Some(applications));
    open_row_menu(&mut workspace);
    assert!(
        workspace.take_context_menu().is_none(),
        "it waits for the list"
    );
    let menu = take_menu(&mut workspace, &context);
    // macOS always has its Open panel of applications for Other….
    let looking: &[&str] = if cfg!(target_os = "macos") {
        &["Looking for Applications…", "-", OTHER]
    } else {
        &["Looking for Applications…"]
    };
    assert_eq!(titles(submenu(&menu)), looking);
    assert!(matches!(
        &submenu(&menu)[0],
        MenuEntry::Item { enabled: false, .. }
    ));
    release.send(()).unwrap();
    // The next menu has the list.
    workspace.answer_context_menu(None, &context);
    let deadline = Instant::now() + Duration::from_secs(10);
    while workspace
        .open_with
        .as_ref()
        .is_some_and(|open_with| open_with.looking("notes.txt"))
    {
        workspace.poll_open_with(&context);
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    open_row_menu(&mut workspace);
    let menu = workspace
        .take_context_menu()
        .expect("no wait for a known list");
    assert_eq!(
        titles(submenu(&menu))[0],
        if cfg!(windows) {
            "TextEdit"
        } else {
            "TextEdit (default)"
        }
    );
}

#[test]
fn an_unavailable_list_shows_the_reason_and_still_offers_the_chooser() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let applications = Arc::new(FakeApplications {
        list: Some(Err("No desktop portal".into())),
        chooser: true,
        ..FakeApplications::default()
    });
    let chosen = applications.chosen.clone();
    let mut workspace = workspace_with(&fixture, &context, Some(applications));
    open_row_menu(&mut workspace);
    let menu = take_menu(&mut workspace, &context);
    let lines = submenu(&menu);
    assert_eq!(titles(lines), ["No desktop portal", "-", OTHER]);
    assert!(matches!(&lines[0], MenuEntry::Item { enabled: false, .. }));
    let MenuEntry::Item { command, .. } = &lines[2] else {
        unreachable!()
    };
    workspace.run_menu_command(command.clone(), &context);
    if cfg!(target_os = "macos") {
        // Finder's Other… is an Open panel of applications.
        assert_eq!(
            workspace.native_picker_request,
            Some(NativePickerPurpose::Application(notes_id(&workspace)))
        );
        return;
    }
    assert_eq!(workspace.open_with_chooser, Some(notes_id(&workspace)));
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert_eq!(chosen.lock().unwrap().as_slice(), [b"notes".to_vec()]);
    assert_eq!(
        workspace.status,
        "Handed notes.txt to the chosen app · Temporary copy"
    );
}
