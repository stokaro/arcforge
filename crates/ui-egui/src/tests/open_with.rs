//! Open With (#163): the platform's applications for a file in the row
//! menu, and its chooser, with the same temporary copy as Open in Default
//! App.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use super::*;
use crate::open_with::{
    Application, Applications, Chooser, ChooserFuture, ChooserOutcome, Listing, OTHER, OpenWith,
    PendingChooser, TITLE,
};
use crate::row_menu::{MenuCommand, MenuEntry};

/// An application's id and the bytes it was handed.
type Opened = (String, Vec<u8>);

/// Applications as a platform would report them, recording what it was
/// asked to open.
#[derive(Default)]
struct FakeApplications {
    list: Option<Result<Vec<Application>, String>>,
    basename_handlers: std::collections::BTreeMap<String, Vec<Application>>,
    listed_sizes: Mutex<Vec<u16>>,
    /// Holds back a list until the test lets it through.
    gate: Mutex<Option<mpsc::Receiver<()>>>,
    opened: Arc<Mutex<Vec<Opened>>>,
    chosen: Arc<Mutex<Vec<Vec<u8>>>>,
    chooser: bool,
    chooser_ready: Option<Arc<AtomicBool>>,
    cancel_choice: bool,
    unconfirmed: Option<String>,
}

impl Applications for FakeApplications {
    fn list_key(&self, name: &str) -> String {
        if self.basename_handlers.is_empty() {
            crate::open_with::type_key(name)
        } else {
            name.rsplit('/').next().unwrap_or(name).into()
        }
    }

    fn list(&self, name: &str, icon_pixels: Option<u16>) -> Result<Vec<Application>, String> {
        self.listed_sizes.lock().unwrap().extend(icon_pixels);
        if let Some(gate) = self.gate.lock().unwrap().as_ref() {
            let _ = gate.recv();
        }
        if let Some(applications) = self.basename_handlers.get(&self.list_key(name)) {
            return Ok(applications.clone());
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

    fn chooser(&self, _parent: AlertParent) -> Option<ChooserFuture> {
        let chosen = self.chosen.clone();
        let cancel_choice = self.cancel_choice;
        let unconfirmed = self.unconfirmed.clone();
        self.chooser.then(|| {
            let chooser: Chooser = Box::new(move |path, _| {
                let bytes = fs::read(path).map_err(|error| error.to_string())?;
                chosen.lock().unwrap().push(bytes);
                Ok(if cancel_choice {
                    ChooserOutcome::Canceled
                } else if let Some(reason) = &unconfirmed {
                    ChooserOutcome::Unconfirmed(reason.clone())
                } else {
                    ChooserOutcome::Opened
                })
            });
            let ready = self.chooser_ready.clone();
            let mut chooser = Some(chooser);
            Box::pin(std::future::poll_fn(move |_| {
                if ready
                    .as_ref()
                    .is_none_or(|ready| ready.load(Ordering::Acquire))
                {
                    std::task::Poll::Ready(chooser.take().unwrap())
                } else {
                    std::task::Poll::Pending
                }
            })) as ChooserFuture
        })
    }

    fn has_chooser(&self) -> bool {
        self.chooser
    }
}

#[test]
fn handler_lookup_keeps_distinct_basenames_when_the_platform_requires_it() {
    let context = egui::Context::default();
    let apps = Arc::new(FakeApplications {
        basename_handlers: [
            ("notes.txt".into(), vec![editor(true)]),
            ("special.txt".into(), vec![editor(false)]),
        ]
        .into(),
        ..FakeApplications::default()
    });
    let mut open_with = OpenWith::new(apps);
    for (name, expected) in [
        ("A/notes.txt", editor(true)),
        ("B/special.txt", editor(false)),
    ] {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            open_with.poll();
            if let Listing::Found(apps) = open_with.listing(name, &context) {
                assert_eq!(apps, [expected]);
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[test]
fn application_lists_cache_a_file_type_at_each_native_icon_size() {
    let context = egui::Context::default();
    let applications = Arc::new(FakeApplications::default());
    let mut open_with = OpenWith::new(applications.clone());
    assert_eq!(
        open_with.listing_at("notes.txt", 16, &context),
        Listing::Looking
    );
    assert_eq!(
        open_with.listing_at("other.TXT", 32, &context),
        Listing::Looking
    );

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        open_with.poll();
        if matches!(
            open_with.listing_at("other.TXT", 32, &context),
            Listing::Found(_)
        ) {
            break;
        }
        assert!(Instant::now() < deadline, "both menu sizes were looked up");
        std::thread::sleep(Duration::from_millis(2));
    }

    assert_eq!(
        open_with.listing_at("readme.TXT", 16, &context),
        Listing::Found(vec![])
    );
    assert_eq!(*applications.listed_sizes.lock().unwrap(), [16, 32]);
}

#[cfg(windows)]
#[test]
fn native_windows_menu_icon_size_uses_the_monitor_scale_without_app_zoom() {
    let context = egui::Context::default();
    for (native_scale, zoom, side) in [
        (None, 1.0, 16),
        (Some(1.0), 2.0, 16),
        (Some(1.25), 1.5, 20),
        (Some(1.5), 1.0, 24),
        (Some(2.0), 0.75, 32),
        (Some(5.0), 1.0, 80),
    ] {
        context.set_zoom_factor(zoom);
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = native_scale;
        let mut output = context.run_ui(input, |_| {});
        output.textures_delta.clear();
        assert_eq!(crate::open_with::menu_icon_pixels(&context), side);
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

/// A menu title as this platform writes it: Windows in sentence case
/// (#502).
fn shown(title: &str) -> String {
    crate::new_archive::platform_case(title)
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
            MenuEntry::Submenu { title, entries, .. } if *title == shown(TITLE) => {
                Some(entries.as_slice())
            }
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
    assert!(!titles(&menu.entries).contains(&shown(TITLE).as_str()));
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
        .position(|title| *title == shown("Open in Default App"))
        .unwrap();
    assert_eq!(top[open + 1], shown(TITLE), "Open With follows Open");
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
    assert_eq!(workspace.temporary.copies().len(), 1, "the copy is kept");
}

#[test]
fn preferred_editor_is_selected_by_extension_and_resolved_again_on_open() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let settings = fixture.directory.join("settings.json");
    let applications = Arc::new(FakeApplications {
        list: Some(Ok(vec![editor(true), editor(false)])),
        ..FakeApplications::default()
    });
    let opened = applications.opened.clone();
    let mut workspace = workspace_with(&fixture, &context, Some(applications.clone()));
    workspace.load_settings(settings.clone(), &context);
    open_row_menu(&mut workspace);
    let menu = take_menu(&mut workspace, &context);
    let zed = (0..)
        .map_while(|index| menu.entry(index).map(|item| (index, item)))
        .find_map(|(index, item)| match item {
            MenuEntry::Item {
                command:
                    MenuCommand::SetPreferredEditor {
                        application: Some(app),
                        ..
                    },
                checked: Some(false),
                ..
            } if app.name == "Zed" => Some(index),
            _ => None,
        })
        .expect("an unchecked preferred-editor choice for Zed");
    workspace.answer_context_menu(Some(zed), &context);
    assert_eq!(
        workspace.preferred_editor("another/FILE.TXT"),
        Some("/apps/Zed")
    );
    assert_eq!(workspace.preferred_editor("file.md"), None);
    drop(workspace);

    let mut workspace = workspace_with(&fixture, &context, Some(applications));
    workspace.load_settings(settings, &context);
    let entry = notes_id(&workspace);
    workspace.open_file(entry, &context);
    finish_job(&mut workspace);
    assert_eq!(
        opened.lock().unwrap().as_slice(),
        [(String::from("/apps/Zed"), b"notes".to_vec())]
    );
    open_row_menu(&mut workspace);
    let menu = take_menu(&mut workspace, &context);
    assert!(titles(&menu.entries).contains(&shown("Open in Default App").as_str()));
    let default = (0..)
        .map_while(|index| menu.entry(index).map(|item| (index, item)))
        .find_map(|(index, item)| match item {
            MenuEntry::Item {
                command:
                    MenuCommand::SetPreferredEditor {
                        application: None, ..
                    },
                checked: Some(false),
                ..
            } => Some(index),
            _ => None,
        })
        .expect("a System Default choice");
    workspace.answer_context_menu(Some(default), &context);
    assert_eq!(workspace.preferred_editor("file.txt"), None);
}

#[test]
fn an_unregistered_preferred_editor_is_never_launched_from_settings() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let settings = fixture.directory.join("settings.json");
    arcforge_core::settings::update(&settings, |settings| {
        settings.set_preferred_editor("txt", Some("/apps/no-longer-installed"));
    })
    .unwrap();
    let applications = Arc::new(FakeApplications {
        list: Some(Ok(vec![editor(true)])),
        ..FakeApplications::default()
    });
    let mut workspace = workspace_with(&fixture, &context, Some(applications.clone()));
    workspace.load_settings(settings, &context);
    workspace.open_file(notes_id(&workspace), &context);
    finish_job(&mut workspace);
    assert!(applications.opened.lock().unwrap().is_empty());
    assert!(workspace.temporary.copies().is_empty());
    assert!(
        workspace
            .error
            .as_deref()
            .unwrap()
            .contains("preferred editor is unavailable")
    );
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
    let first = shown("Looking for Applications…");
    let looking: &[&str] = if cfg!(target_os = "macos") {
        &[first.as_str(), "-", OTHER]
    } else {
        &[first.as_str()]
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
        .is_some_and(|open_with| open_with.looking("notes.txt", &context))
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
    assert_eq!(
        workspace
            .open_with_chooser
            .as_ref()
            .map(|pending| pending.entry),
        Some(notes_id(&workspace))
    );
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert_eq!(chosen.lock().unwrap().as_slice(), [b"notes".to_vec()]);
    assert_eq!(
        workspace.status,
        "Handed notes.txt to the chosen app · Temporary copy"
    );
}

#[test]
fn canceling_open_with_releases_the_temporary_copy_and_preserves_selection() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let applications = Arc::new(FakeApplications {
        chooser: true,
        cancel_choice: true,
        ..FakeApplications::default()
    });
    let chosen = applications.chosen.clone();
    let mut workspace = workspace_with(&fixture, &context, Some(applications));
    let entry = notes_id(&workspace);
    workspace.select_row_key(&RowKey::Entry(entry), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.open_with_chooser = Some(PendingChooser::new(entry, workspace.generation, &context));

    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);

    assert_eq!(chosen.lock().unwrap().as_slice(), [b"notes".to_vec()]);
    assert_eq!(workspace.selected, Some(entry));
    assert!(
        workspace.temporary.copies().is_empty(),
        "dismissing the chooser without opening the file must release the temporary copy"
    );
    assert_eq!(workspace.status, "File open canceled.");
    assert!(workspace.error.is_none());
}

#[test]
fn a_pending_application_chooser_does_not_open_an_entry_from_a_new_generation() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let ready = Arc::new(AtomicBool::new(false));
    let applications = Arc::new(FakeApplications {
        chooser: true,
        chooser_ready: Some(ready.clone()),
        ..FakeApplications::default()
    });
    let chosen = applications.chosen.clone();
    let mut workspace = workspace_with(&fixture, &context, Some(applications));
    let entry = notes_id(&workspace);
    workspace.open_with_chooser = Some(PendingChooser::new(entry, workspace.generation, &context));
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.native_picker_pending());
    assert!(workspace.current.is_none());

    workspace.generation += 1;
    ready.store(true, Ordering::Release);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(!workspace.native_picker_pending());
    assert!(workspace.current.is_none());
    assert!(chosen.lock().unwrap().is_empty());
}

#[test]
fn an_unconfirmed_handoff_keeps_the_file_available_to_the_chosen_app() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let applications = Arc::new(FakeApplications {
        chooser: true,
        unconfirmed: Some("The desktop stopped responding.".into()),
        ..FakeApplications::default()
    });
    let mut workspace = workspace_with(&fixture, &context, Some(applications));
    let entry = notes_id(&workspace);
    workspace.open_with_chooser = Some(PendingChooser::new(entry, workspace.generation, &context));
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);

    let [copy] = workspace.temporary.copies() else {
        panic!("keep the file when the chooser may already have handed it off");
    };
    assert_eq!(fs::read(copy.path()).unwrap(), b"notes");
    assert_eq!(
        workspace.status,
        "Could not confirm opening notes.txt · Temporary copy kept"
    );
    assert!(workspace.error.is_none());
}

/// A double-click opens an archive inside the archive in the window (#54),
/// unless an editor was chosen for its kind: that choice still wins, and
/// the row menu keeps it first.
#[test]
fn a_preferred_editor_for_an_archive_kind_keeps_the_double_click() {
    let fixture = Fixture::new(b"unused.txt");
    let inner = stored_zip(b"a.txt", b"alpha");
    fs::write(&fixture.path, stored_zip_entries(&[(b"inner.zip", &inner)])).unwrap();
    let context = egui::Context::default();
    let settings = fixture.directory.join("settings.json");
    arcforge_core::settings::update(&settings, |settings| {
        settings.set_preferred_editor("zip", Some("/apps/Zed"));
    })
    .unwrap();
    let applications = Arc::new(FakeApplications {
        list: Some(Ok(vec![editor(true), editor(false)])),
        ..FakeApplications::default()
    });
    let opened = applications.opened.clone();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_applications(applications);
    workspace.load_settings(settings, &context);
    let document = workspace.document.clone().unwrap();
    let inner_id = document.snapshot.entries[0].id;
    assert_eq!(
        workspace.double_click(inner_id),
        crate::open_choice::DoubleClick::Program
    );
    workspace.select_row_key(&RowKey::Entry(inner_id), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let menu = workspace.row_menu(&document, &RowKey::Entry(inner_id));
    let titles = titles(&menu);
    assert_eq!(titles[0], shown("Open in Preferred Editor"));
    let archive = titles
        .iter()
        .position(|title| *title == shown("Open Archive"))
        .expect("Open Archive is still offered");
    let default_app = titles
        .iter()
        .position(|title| *title == shown("Open in Default App"))
        .unwrap();
    assert!(archive > default_app);

    workspace.open_file(inner_id, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 0);
    assert_eq!(
        opened.lock().unwrap().as_slice(),
        [(String::from("/apps/Zed"), inner)]
    );
}
