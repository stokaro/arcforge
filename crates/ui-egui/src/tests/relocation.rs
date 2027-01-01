//! Moving, renaming and trashing the opened archive file (#141).

use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;
use crate::relocation::Move;
use crate::{Desktop, MoveTarget, TrashFile};

/// A Trash that records what it was given, or refuses it.
#[derive(Default)]
struct FakeTrash {
    trashed: Arc<Mutex<Vec<PathBuf>>>,
    refuse: bool,
}

impl Desktop for FakeTrash {
    fn reveal(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }

    fn system(&self) -> String {
        "TestOS".into()
    }

    fn trash(&self, _: Option<raw_window_handle::RawWindowHandle>) -> TrashFile {
        let trashed = Arc::clone(&self.trashed);
        let refuse = self.refuse;
        Box::new(move |path: &Path| {
            if refuse {
                return Err("the volume has no Trash".into());
            }
            trashed.lock().unwrap().push(path.to_owned());
            fs::remove_file(path).map_err(|error| error.to_string())
        })
    }
}

pub(super) fn finish_relocation(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while workspace.relocating.is_some() {
        workspace.poll_relocation(context);
        assert!(Instant::now() < deadline, "the move did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
    finish_job(workspace);
}

fn document_path(workspace: &ArchiveWorkspace) -> Option<PathBuf> {
    Some(workspace.document.as_ref()?.snapshot.path().to_owned())
}

#[test]
fn a_move_to_another_folder_reopens_the_archive_there_and_keeps_it_recent() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let folder = fixture.directory.join("Archive Folder");
    fs::create_dir(&folder).unwrap();
    assert!(workspace.toolbar_state().can_move_archive);

    // A clean archive goes straight to the folder panel.
    workspace.dispatch_command(
        WorkspaceCommand::MoveArchive(MoveTarget::ChooseFolder),
        &context,
    );
    assert!(workspace.transition.is_none());
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::MoveFolder)
    );
    workspace.native_picker_request = None;
    workspace.move_into(folder.clone(), &context);
    assert!(
        !workspace.toolbar_state().can_move_archive,
        "one move at a time"
    );
    finish_relocation(&mut workspace, &context);

    let moved = folder.join("fixture.zip");
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(document_path(&workspace), Some(moved.clone()));
    assert!(!fixture.path.exists());
    assert_eq!(workspace.recent_archives.first(), Some(&moved));
    assert!(!workspace.recent_archives.contains(&fixture.path));
    assert_eq!(workspace.status, "Moved fixture.zip to Archive Folder.");
}

#[cfg(target_os = "macos")]
#[test]
fn mac_a_verified_copy_opens_and_reports_both_locations_if_removal_fails() {
    for reveal in [false, true] {
        let fixture = Fixture::new(b"entry.txt");
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        let original = fs::read(&fixture.path).unwrap();
        let folder = fixture.directory.join("Projects");
        fs::create_dir(&folder).unwrap();
        let copy = folder.join("Field notes.zip");
        fs::copy(&fixture.path, &copy).unwrap();
        let desktop = Arc::new(super::open_failure::Shown::default());
        workspace.set_desktop(desktop.clone());
        let answer = if reveal {
            NativeAlertAnswer::Action(0)
        } else {
            NativeAlertAnswer::Cancel
        };
        let alerts = super::temporary_copies::script_alerts(&mut workspace, &[answer]);
        workspace.relocating = Some(crate::relocation::Relocating::verified_copy(
            fixture.path.clone(),
            copy.clone(),
            "Permission denied",
        ));
        finish_relocation(&mut workspace, &context);
        assert_eq!(document_path(&workspace).as_ref(), Some(&copy));
        assert_eq!(workspace.recent_archives.first(), Some(&copy));
        assert!(!workspace.recent_archives.contains(&fixture.path));
        assert!(
            workspace.status.contains("original"),
            "{}",
            workspace.status
        );
        assert!(workspace.native_alert_pending());
        workspace.service_native_picker(&NoNativeParent, &context);
        workspace.service_native_picker(&NoNativeParent, &context);
        assert!(!workspace.native_alert_pending());
        let alerts = alerts.lock().unwrap();
        assert_eq!(alerts.len(), 1);
        let notice = &alerts[0];
        assert_eq!(notice.kind, AlertKind::Warning);
        assert_eq!(notice.dismiss, Dismiss::Ok);
        assert_eq!(notice.default_action(), None);
        assert_eq!(notice.actions.len(), 1);
        assert_eq!(notice.actions[0].label, "Show in Finder");
        assert!(notice.detail.contains(&native_path::display(&fixture.path)));
        assert!(notice.detail.contains(&native_path::display(&copy)));
        assert!(notice.detail.contains("Permission denied"));
        assert!(notice.detail.contains("verified"));
        if reveal {
            let deadline = Instant::now() + Duration::from_secs(5);
            while desktop.0.lock().unwrap().is_empty() {
                assert!(
                    Instant::now() < deadline,
                    "Finder never received the original"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            assert_eq!(
                desktop.0.lock().unwrap().as_slice(),
                std::slice::from_ref(&fixture.path)
            );
        } else {
            assert!(desktop.0.lock().unwrap().is_empty());
        }
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
        assert_eq!(fs::read(&copy).unwrap(), original);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn mac_a_move_cannot_claim_the_original_still_exists_after_an_external_rename() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let copy = fixture.directory.join("copy.zip");
    fs::copy(&fixture.path, &copy).unwrap();
    let elsewhere = fixture.directory.join("elsewhere.zip");
    fs::rename(&fixture.path, &elsewhere).unwrap();
    let alerts =
        super::temporary_copies::script_alerts(&mut workspace, &[NativeAlertAnswer::Cancel]);
    workspace.relocating = Some(crate::relocation::Relocating::verified_copy(
        fixture.path.clone(),
        copy.clone(),
        "No such file or directory",
    ));
    finish_relocation(&mut workspace, &context);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(document_path(&workspace).as_ref(), Some(&copy));
    let alerts = alerts.lock().unwrap();
    assert_eq!(alerts.len(), 1);
    let notice = &alerts[0];
    assert!(!notice.question.contains("still in place"));
    assert!(!notice.detail.contains("was kept"));
    assert!(!workspace.status.contains("was kept"));
    assert!(notice.detail.contains("No such file or directory"));
    assert!(notice.detail.contains(&native_path::display(&fixture.path)));
    assert!(notice.detail.contains(&native_path::display(&copy)));
    assert!(!fixture.path.exists());
    assert_eq!(fs::read(&elsewhere).unwrap(), fs::read(&copy).unwrap());
}

#[cfg(target_os = "macos")]
#[test]
fn mac_a_move_status_cannot_follow_a_failed_or_canceled_reopen_to_another_document() {
    for stop in [false, true] {
        let fixture = Fixture::new(b"entry.txt");
        let other = Fixture::new(b"other.txt");
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        let copy = fixture.directory.join("disconnected.zip");
        if stop {
            fs::copy(&fixture.path, &copy).unwrap();
        }
        let _alerts =
            super::temporary_copies::script_alerts(&mut workspace, &[NativeAlertAnswer::Cancel]);
        workspace.relocating = Some(crate::relocation::Relocating::verified_copy(
            fixture.path.clone(),
            copy,
            "Permission denied",
        ));
        workspace.poll_relocation(&context);
        assert!(workspace.current.is_some());
        if stop {
            workspace.cancel_worker();
        } else {
            finish_job(&mut workspace);
        }
        workspace.service_native_picker(&NoNativeParent, &context);
        workspace.service_native_picker(&NoNativeParent, &context);
        assert!(workspace.relocated_status.is_none(), "stop = {stop}");
        workspace.open(other.path.clone(), &context);
        finish_job(&mut workspace);
        assert_eq!(document_path(&workspace).as_ref(), Some(&other.path));
        assert!(!workspace.status.contains("disconnected.zip"));
        assert_eq!(entry_name(&workspace, 0), "other.txt");
    }
}

#[cfg(unix)]
#[test]
fn moving_to_an_alias_of_a_recovery_folder_forgets_the_recent_archive() {
    use arcforge_core::archive::temporary::{Sensitivity, process_session};

    let fixture = Fixture::new(b"entry.txt");
    let folder = process_session()
        .unwrap()
        .private_folder("test", Sensitivity::Ordinary)
        .unwrap();
    let alias = fixture.directory.join("alias");
    std::os::unix::fs::symlink(folder.path(), &alias).unwrap();
    let settings = fixture.directory.join("settings.json");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings.clone(), &context);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.poll_background(&context);
    assert_eq!(
        workspace.recent_archives,
        std::slice::from_ref(&fixture.path)
    );

    workspace.move_into(alias.clone(), &context);
    finish_relocation(&mut workspace, &context);
    assert_eq!(document_path(&workspace), Some(alias.join("fixture.zip")));
    assert!(workspace.recent_archives.is_empty());
    drop(workspace);
    assert!(
        Settings::load(&settings)
            .unwrap()
            .recent_archives()
            .is_empty()
    );
}

#[test]
fn staged_edits_are_asked_about_and_dont_save_renames_the_original() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();

    workspace.dispatch_command(WorkspaceCommand::MoveArchive(MoveTarget::Rename), &context);
    assert_eq!(
        asked(&workspace),
        Some((Transition::Move(Move::Rename), Prompt::SaveChanges))
    );
    workspace.answer_transition(Decision::Cancel, &context);
    assert!(workspace.native_picker_request.is_none());
    assert!(workspace.toolbar_state().dirty);

    workspace.dispatch_command(WorkspaceCommand::MoveArchive(MoveTarget::Rename), &context);
    workspace.answer_transition(Decision::Proceed, &context);
    // Rename opens the save panel in the archive's own folder.
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::MoveAs)
    );
    assert_eq!(
        workspace.move_panel_folder.as_deref(),
        Some(&*fixture.directory)
    );
    workspace.native_picker_request = None;
    let renamed = fixture.directory.join("renamed.zip");
    workspace.move_as(renamed.clone(), &context);
    finish_relocation(&mut workspace, &context);

    assert_eq!(document_path(&workspace), Some(renamed.clone()));
    assert_eq!(
        fs::read(&renamed).unwrap(),
        original,
        "the edits were not saved"
    );
    assert!(!workspace.toolbar_state().dirty);
    assert_eq!(workspace.status, "Renamed fixture.zip to renamed.zip.");
}

#[test]
fn the_rename_panel_of_windows_has_the_archives_own_suffix() {
    let panel = |label, name| crate::relocation::panel_type(label, name);
    let typed = |label: &str, suffix: &str| Some((label.to_owned(), suffix.to_owned()));
    assert_eq!(panel("ZIP", "Report.zip"), typed("ZIP archive", "zip"));
    assert_eq!(panel("ZIP", "Book.epub"), typed("ZIP archive", "epub"));
    assert_eq!(panel("ZIP", "Report"), None);
}

#[test]
fn a_renamed_tar_in_a_stream_keeps_both_parts_of_its_suffix() {
    let whole = |source: &str, chosen: &str| {
        crate::relocation::with_tar_suffix(Path::new(source), Path::new(chosen))
    };
    assert_eq!(
        whole("Old/Notes.tar.gz", "New/Trip.gz"),
        Some(PathBuf::from("New/Trip.tar.gz"))
    );
    assert_eq!(whole("Notes.TAR.GZ", "v1.2.gz"), Some("v1.2.TAR.gz".into()));
    for (source, chosen) in [
        ("Notes.tar.gz", "Trip.tar.gz"),
        ("Notes.tar.gz", "Trip.zip"),
        ("Notes.tar.gz", "Trip"),
        ("Notes.gz", "Trip.gz"),
        ("tar.gz", "Trip.gz"),
    ] {
        assert_eq!(whole(source, chosen), None, "{source} to {chosen}");
    }
}

#[test]
fn save_from_the_move_alert_saves_then_moves_the_saved_archive() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let folder = fixture.directory.join("Saved");
    fs::create_dir(&folder).unwrap();

    workspace.dispatch_command(
        WorkspaceCommand::MoveArchive(MoveTarget::ChooseFolder),
        &context,
    );
    workspace.answer_transition(Decision::Save, &context);
    finish_job(&mut workspace);
    workspace.resume_transition(&context);
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::MoveFolder)
    );
    workspace.native_picker_request = None;
    workspace.move_into(folder.clone(), &context);
    finish_relocation(&mut workspace, &context);

    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.path(), folder.join("fixture.zip"));
    assert_eq!(document.snapshot.entries.len(), 1, "the deletion was saved");
}

#[test]
fn a_failed_move_keeps_the_file_the_document_and_its_edits() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();

    workspace.dispatch_command(
        WorkspaceCommand::MoveArchive(MoveTarget::ChooseFolder),
        &context,
    );
    workspace.answer_transition(Decision::Proceed, &context);
    workspace.native_picker_request = None;
    // The folder went away after the panel closed.
    workspace.move_into(fixture.directory.join("gone"), &context);
    finish_relocation(&mut workspace, &context);

    assert_eq!(document_path(&workspace), Some(fixture.path.clone()));
    assert!(
        workspace.toolbar_state().dirty,
        "the edits are still staged"
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_eq!(workspace.status, "fixture.zip was not moved.");
    let error = workspace.error.as_deref().unwrap_or_default();
    assert!(error.contains("It is where it was"), "{error}");
}

/// File and More use this same list. A machine without any of the standard
/// folders must still offer the folder panel after just one separator (#800).
#[test]
fn the_move_menu_separates_only_nonempty_folder_groups() {
    use crate::{MenuCommand, MenuEntry, Place};
    use MoveTarget::{ChooseFolder, Favorite, Trash};
    use WorkspaceCommand::{MoveArchive, OpenPlacesSettings};

    let fixture = Fixture::new(b"entry.txt");
    let mut workspace = opened_workspace(&fixture, &egui::Context::default());
    workspace.favorite_places.clear();
    let commands = |menu: Vec<MenuEntry>| {
        menu.into_iter()
            .map(|entry| match entry {
                MenuEntry::Item {
                    command: MenuCommand::Workspace(command),
                    ..
                } => Some(command),
                MenuEntry::Separator => None,
                other => panic!("unexpected move item {other:?}"),
            })
            .collect::<Vec<_>>()
    };
    let trash = Some(MoveArchive(Trash));
    let choose = Some(MoveArchive(ChooseFolder));
    let settings = Some(OpenPlacesSettings);
    assert_eq!(
        commands(workspace.move_menu_for_places([])),
        [trash.clone(), None, choose.clone(), settings.clone()]
    );
    let desktop = Place::Desktop;
    let place = Some(MoveArchive(MoveTarget::Place(desktop)));
    assert_eq!(
        commands(workspace.move_menu_for_places([desktop])),
        [
            trash.clone(),
            None,
            place,
            None,
            choose.clone(),
            settings.clone()
        ]
    );
    workspace
        .favorite_places
        .push(arcforge_core::settings::FavoritePlace {
            label: "Shelf".into(),
            path: fixture.directory.join("Shelf"),
        });
    assert_eq!(
        commands(workspace.move_menu_for_places([])),
        [
            trash,
            None,
            Some(MoveArchive(Favorite(0))),
            None,
            choose,
            settings
        ]
    );
}

/// Settings > Places is one list: Files shows it, and the Move menu offers
/// it as a destination (#67).
#[test]
fn the_move_menu_offers_the_folders_the_user_added_to_files() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let shelf = fixture.directory.join("Shelf");
    fs::create_dir(&shelf).unwrap();
    workspace.favorite_places = [("Server", "gone"), ("My Shelf", "Shelf")]
        .map(|(label, name)| arcforge_core::settings::FavoritePlace {
            path: fixture.directory.join(name),
            label: label.into(),
        })
        .into();
    let items = |workspace: &ArchiveWorkspace| -> Vec<(String, bool, crate::MenuCommand)> {
        workspace
            .move_menu()
            .into_iter()
            .filter_map(|entry| match entry {
                crate::MenuEntry::Item {
                    title,
                    enabled,
                    command,
                    ..
                } => Some((title, enabled, command)),
                _ => None,
            })
            .collect()
    };
    let shown = items(&workspace);
    let (_, enabled, command) = shown
        .iter()
        .find(|(title, _, _)| title == "My Shelf")
        .expect("the added folder");
    assert!(enabled);
    assert!(
        shown.iter().any(|(_, enabled, command)| *enabled
            && *command == crate::MenuCommand::Workspace(WorkspaceCommand::OpenPlacesSettings)),
        "{shown:?}"
    );
    let state = workspace.toolbar_state();
    let labels: Vec<&str> = state
        .move_places
        .iter()
        .map(|place| place.label.as_str())
        .collect();
    assert_eq!(labels, ["Server", "My Shelf"]);

    let crate::MenuCommand::Workspace(command) = command.clone() else {
        panic!("not a command of the workspace: {command:?}");
    };
    assert_eq!(
        command,
        WorkspaceCommand::MoveArchive(MoveTarget::Favorite(1))
    );
    workspace.dispatch_command(command, &context);
    finish_relocation(&mut workspace, &context);
    assert_eq!(document_path(&workspace), Some(shelf.join("fixture.zip")));

    workspace.dispatch_command(WorkspaceCommand::OpenPlacesSettings, &context);
    let form = workspace
        .form(crate::FormWindow::Settings, &context)
        .unwrap();
    assert_eq!(form.pages[form.page].title, "Places");
}

/// Two folders of one name are told apart by their paths, in the menu and
/// in Find a Command, which runs a command by its place in the menus.
#[test]
fn folders_of_one_name_are_told_apart_and_the_chosen_one_is_used() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Nix);
    let mut workspace = opened_workspace(&fixture, &context);
    let folders = ["work", "server"].map(|parent| {
        let folder = fixture.directory.join(parent).join("Archive");
        fs::create_dir_all(&folder).unwrap();
        folder
    });
    let place = |path: &Path, label: &str| arcforge_core::settings::FavoritePlace {
        path: path.to_owned(),
        label: label.into(),
    };
    workspace.favorite_places = vec![
        place(&folders[0], "Archive"),
        place(&folders[1], "Archive"),
        place(&fixture.directory, "Documents"),
        place(&fixture.directory.join("work"), "Work"),
    ];
    let labels: Vec<String> = workspace
        .toolbar_state()
        .move_places
        .into_iter()
        .map(|place| place.label)
        .collect();
    let with_path = |label: &str, path: &Path| format!("{label} ({})", native_path::display(path));
    assert_eq!(
        labels,
        [
            with_path("Archive", &folders[0]),
            with_path("Archive", &folders[1]),
            with_path("Documents", &fixture.directory),
            "Work".into(),
        ]
    );

    workspace.dispatch_command(WorkspaceCommand::FindCommand, &context);
    let form = workspace
        .form(crate::FormWindow::Commands, &context)
        .unwrap();
    let arcforge_form::Control::Table(table) = &form.pages[0].rows[0].control else {
        panic!("not a table");
    };
    let mut keys: Vec<u32> = table.rows.iter().map(|row| row.key).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(
        keys.len(),
        table.rows.len(),
        "every command has its own key"
    );
    let second = table
        .rows
        .iter()
        .find(|row| row.cells[0] == labels[1])
        .unwrap();
    assert!(second.enabled);
    let run = arcforge_form::FormEvent::TableButton {
        row: form.pages[0].rows[0].key,
        button: form.accept.as_ref().unwrap().button,
        item: Some(second.key),
    };
    workspace.apply_form_event(crate::FormWindow::Commands, run, &context);
    finish_relocation(&mut workspace, &context);
    assert_eq!(
        document_path(&workspace),
        Some(folders[1].join("fixture.zip"))
    );
}

/// Saving can take a while, and the list of folders may change meanwhile.
#[test]
fn the_archive_goes_to_the_folder_that_was_chosen_before_the_save() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let folders = ["first", "second"].map(|name| {
        let folder = fixture.directory.join(name);
        fs::create_dir(&folder).unwrap();
        folder
    });
    workspace.favorite_places = folders
        .iter()
        .map(|folder| arcforge_core::settings::FavoritePlace {
            path: folder.clone(),
            label: archive_label(folder),
        })
        .collect();
    workspace.dispatch_command(
        WorkspaceCommand::MoveArchive(MoveTarget::Favorite(0)),
        &context,
    );
    workspace.favorite_places.remove(0);
    workspace.answer_transition(Decision::Save, &context);
    finish_job(&mut workspace);
    workspace.resume_transition(&context);
    finish_relocation(&mut workspace, &context);
    assert_eq!(
        document_path(&workspace),
        Some(folders[0].join("fixture.zip"))
    );
}

#[test]
fn a_file_of_the_same_name_is_replaced_only_through_the_save_panel() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();
    let folder = fixture.directory.join("Desktop");
    fs::create_dir(&folder).unwrap();
    let existing = folder.join("fixture.zip");
    fs::write(&existing, b"older file").unwrap();

    workspace.move_into(folder.clone(), &context);
    finish_relocation(&mut workspace, &context);
    assert_eq!(document_path(&workspace), Some(fixture.path.clone()));
    assert_eq!(workspace.status, "Desktop already has fixture.zip.");
    assert_eq!(workspace.error, None);
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::MoveAs)
    );
    assert_eq!(workspace.move_panel_folder.as_deref(), Some(&*folder));
    assert_eq!(fs::read(&existing).unwrap(), b"older file");

    // The panel asked before replacing it.
    workspace.native_picker_request = None;
    workspace.move_as(existing.clone(), &context);
    finish_relocation(&mut workspace, &context);
    assert_eq!(document_path(&workspace), Some(existing.clone()));
    assert_eq!(fs::read(&existing).unwrap(), original);
}

#[test]
fn move_to_trash_closes_the_archive_and_forgets_it() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    assert!(
        !workspace.toolbar_state().can_trash_archive,
        "no Trash without the desktop"
    );
    workspace.dispatch_command(WorkspaceCommand::MoveArchive(MoveTarget::Trash), &context);
    assert!(workspace.trash_request.is_none());

    let desktop = Arc::new(FakeTrash::default());
    workspace.set_desktop(desktop.clone());
    assert!(workspace.toolbar_state().can_trash_archive);
    workspace.dispatch_command(WorkspaceCommand::MoveArchive(MoveTarget::Trash), &context);
    assert_eq!(workspace.trash_request.as_deref(), Some(&*fixture.path));
    workspace.service_trash(None, &context);
    finish_relocation(&mut workspace, &context);

    assert_eq!(
        *desktop.trashed.lock().unwrap(),
        std::slice::from_ref(&fixture.path)
    );
    assert!(workspace.document.is_none());
    assert!(!workspace.recent_archives.contains(&fixture.path));
    assert_eq!(
        workspace.status,
        format!("Moved fixture.zip to {}.", crate::relocation::TRASH_NAME)
    );
}

#[test]
fn a_refused_trash_keeps_the_archive_open() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_desktop(Arc::new(FakeTrash {
        refuse: true,
        ..FakeTrash::default()
    }));
    workspace.dispatch_command(WorkspaceCommand::MoveArchive(MoveTarget::Trash), &context);
    workspace.service_trash(None, &context);
    finish_relocation(&mut workspace, &context);

    assert_eq!(document_path(&workspace), Some(fixture.path.clone()));
    assert!(fixture.path.exists());
    let error = workspace.error.as_deref().unwrap_or_default();
    assert!(error.contains("the volume has no Trash"), "{error}");
}
