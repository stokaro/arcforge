//! The desktop must receive the saved archive, never the temporary copy of a
//! nested file or the unedited source of a staged document.

use super::*;

fn no_show<T: ?Sized>(_: &T, _: &dyn Fn() -> Result<(), String>) -> Result<(), String> {
    panic!("an unexpected request to reopen a mounted folder")
}

fn file_command(workspace: &ArchiveWorkspace) -> Option<bool> {
    let menus = workspace.desktop_menus();
    let MenuEntry::Submenu { entries, .. } = menus.first().unwrap() else {
        panic!("no File menu")
    };
    entries.iter().find_map(|item| match item {
        MenuEntry::Item {
            title,
            enabled,
            command: MenuCommand::Workspace(WorkspaceCommand::OpenAsFolder),
            ..
        } => {
            assert_eq!(
                title,
                if cfg!(windows) {
                    "Open as folder"
                } else {
                    "Open as Folder"
                }
            );
            Some(*enabled)
        }
        _ => None,
    })
}

fn finish_opening(workspace: &mut ArchiveWorkspace) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while workspace.file_job_active() {
        workspace.poll();
        assert!(
            std::time::Instant::now() < deadline,
            "archive folder worker"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn flatpak_explains_the_disabled_action_and_keeps_zip_commands() {
    use arcforge_platform_fs::archive_folders::MountRestriction;
    let context = egui::Context::default();
    let fixture = Fixture::new(b"proof.txt");
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_archive_folder_restriction(MountRestriction::Flatpak);
    let menus = workspace.desktop_menus();
    let MenuEntry::Submenu { entries, .. } = &menus[0] else {
        panic!("no File menu")
    };
    assert!(entries.iter().any(|entry| matches!(entry, MenuEntry::Item {
        title, enabled: false, command: MenuCommand::Workspace(WorkspaceCommand::OpenAsFolder), ..
    } if title == "Open as Folder (no mount access in Flatpak)")));
    assert!(!entries.iter().any(
        |entry| matches!(entry, MenuEntry::Submenu { title, .. } if title == "Mounted Archives")
    ));
    workspace.dispatch_command(WorkspaceCommand::OpenAsFolder, &context);
    assert!(!workspace.file_job_active());
    workspace.file_manager_action_on_owned_archive(
        &fixture.path,
        crate::ArchiveFileAction::OpenAsFolder,
        &context,
    );
    let error = workspace
        .error
        .take()
        .expect("explain the package restriction");
    assert!(
        error.contains("Flatpak") && error.contains("AppImage"),
        "{error}"
    );
    assert!(!workspace.file_job_active());
    assert_eq!(
        workspace.archive_window_paths().next(),
        Some(fixture.path.as_path())
    );
    assert!(workspace.toolbar_state().can_extract_all);
    assert!(workspace.toolbar_state().can_edit_comment);
    workspace.edit(EditAction::Comment("Field notes".into()), &context);
    finish_job(&mut workspace);
    assert!(workspace.has_staged_edits());
    workspace.file_manager_action_on_owned_archive(
        &fixture.path,
        crate::ArchiveFileAction::OpenAsFolder,
        &context,
    );
    let error = workspace
        .error
        .take()
        .expect("still unavailable in Flatpak");
    assert!(
        error.contains("Flatpak") && !error.contains("discard"),
        "{error}"
    );
    assert_eq!(
        workspace.document.as_ref().unwrap().edits.archive_comment(),
        Some("Field notes")
    );
}

#[test]
fn an_archive_folder_uses_the_open_version_and_reports_omitted_entries() {
    let fixture = Fixture::new(b"proof.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    assert_eq!(file_command(&workspace), None);
    workspace.set_archive_folders(
        |path, expected, check, _| {
            let (revision, interpretation) = expected.unwrap();
            assert!(path.is_file());
            assert_eq!(interpretation, Some("zip@0"));
            assert!(!revision.is_empty());
            check()?;
            Ok(2)
        },
        no_show,
    );
    assert_eq!(file_command(&workspace), Some(true));
    workspace.dispatch_command(WorkspaceCommand::OpenAsFolder, &context);
    assert!(workspace.file_job_active());
    assert_eq!(file_command(&workspace), Some(false));
    finish_opening(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(
        workspace.status.contains("read-only"),
        "{}",
        workspace.status
    );
    assert!(workspace.status.contains("2 entries omitted"));
}

#[test]
fn opening_a_large_folder_shows_how_far_it_is_until_it_is_canceled() {
    let fixture = Fixture::new(b"proof.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_archive_folders(
        |_, _, check, progress| {
            progress(1024, 100_000);
            loop {
                check()?;
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        },
        no_show,
    );
    workspace.dispatch_command(WorkspaceCommand::OpenAsFolder, &context);
    assert_eq!(workspace.status, "Opening archive as a folder…");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !workspace.status.ends_with("1024 of 100000 entries") {
        assert!(std::time::Instant::now() < until, "{}", workspace.status);
        workspace.poll_archive_folders();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let size = egui::vec2(1280.0, 800.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let (stop, _) = painted_text_rect(&output, "Stop").expect("a button beside the count");
    let button = egui::PointerButton::Primary;
    click_workspace(&context, &mut workspace, size, stop.center(), button, 1);
    assert!(!workspace.archive_folders.can_cancel());
    finish_opening(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(workspace.status, "Opening the folder was canceled.");
}

#[test]
fn archive_folder_commands_refuse_staged_unavailable_or_stale_documents() {
    let fixture = Fixture::new(b"proof.txt");
    let context = egui::Context::default();
    for mut workspace in [
        ArchiveWorkspace::default(),
        workspace_with_staged_deletion(&fixture, &context),
    ] {
        workspace.set_archive_folders(|_, _, _, _| panic!("the helper started"), no_show);
        assert_eq!(file_command(&workspace), Some(false));
        workspace.dispatch_command(WorkspaceCommand::OpenAsFolder, &context);
        assert!(!workspace.file_job_active());
    }
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_archive_folders(|_, _, _, _| panic!("the helper started"), no_show);
    workspace.source_changed = true;
    assert_eq!(file_command(&workspace), Some(false));
    workspace.source_changed = false;
    fs::write(&fixture.path, stored_zip(b"another.txt", b"new")).unwrap();
    workspace.dispatch_command(WorkspaceCommand::OpenAsFolder, &context);
    finish_opening(&mut workspace);
    assert!(workspace.error.is_some());
    assert!(!workspace.status.contains("opened as a folder"));
}

#[test]
fn a_long_folder_start_is_cancelable_and_does_not_close_the_archive() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"proof.txt");
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_archive_folders(
        |_, _, check, _| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
            while std::time::Instant::now() < deadline {
                check()?;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("no cancellation received")
        },
        no_show,
    );
    workspace.dispatch_command(WorkspaceCommand::OpenAsFolder, &context);
    assert!(workspace.toolbar_state().can_cancel);
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    finish_opening(&mut workspace);
    assert!(
        workspace.status.contains("canceled"),
        "{}",
        workspace.status
    );
    assert!(workspace.error.is_none());
    assert_eq!(file_command(&workspace), Some(true));
}

#[test]
fn the_menu_uses_prepared_properties_and_the_actual_provider_capability() {
    use std::io::Write;
    let fixture = Fixture::new(b"proof.txt");
    let mut doc = fixture.document();
    Arc::get_mut(&mut doc).unwrap().properties.header_encrypted = Some(true);
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_archive_folders(|_, _, _, _| panic!("the helper started"), no_show);
    workspace.document = Some(doc);
    assert_eq!(
        file_command(&workspace),
        Some(false),
        "use the prepared properties"
    );

    let context = egui::Context::default();
    let path = fixture.directory.join("Budget.csv.gz");
    let mut encoder = flate2::write::GzEncoder::new(
        fs::File::create(&path).unwrap(),
        flate2::Compression::fast(),
    );
    encoder.write_all(b"year,total\n2026,1\n").unwrap();
    encoder.finish().unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_archive_folders(|_, _, _, _| panic!("the helper started"), no_show);
    workspace.open(path, &context);
    finish_job(&mut workspace);
    assert!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .snapshot
            .capabilities()
            .supports(ArchiveCapability::Extract)
    );
    assert_eq!(
        file_command(&workspace),
        Some(false),
        "a standalone stream has no folder reader"
    );
    workspace.dispatch_command(WorkspaceCommand::OpenAsFolder, &context);
    assert!(!workspace.file_job_active());
}

#[cfg(target_os = "linux")]
#[test]
fn a_refresh_never_retargets_a_menu_item_or_a_command_search_result() {
    use arcforge_platform_fs::archive_folders::{MountKey, MountedArchive};
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_archive_folders(|_, _, _, _| unreachable!(), no_show);
    let mounted = |id| MountedArchive {
        key: MountKey {
            id,
            path: "/test/archive-AB12cd".into(),
        },
        label: "Notes.zip".into(),
    };
    let unmount = |workspace: &ArchiveWorkspace| {
        crate::forms::find_commands(&workspace.desktop_menus())
            .into_iter()
            .find(|found| {
                matches!(
                    found.command,
                    MenuCommand::Workspace(WorkspaceCommand::UnmountArchive(_))
                ) && found.enabled
            })
            .map(|found| found.key)
    };
    workspace.archive_folders.mounts = vec![mounted(1)];
    let original = unmount(&workspace).unwrap();
    workspace
        .archive_folders
        .menu(true, &egui::Context::default());
    assert_eq!(
        unmount(&workspace),
        None,
        "a cached choice cannot move under the pointer"
    );
    workspace.archive_folders = Default::default();
    workspace.set_archive_folders(|_, _, _, _| unreachable!(), no_show);
    workspace.archive_folders.mounts = vec![mounted(2)];
    assert_ne!(unmount(&workspace).unwrap(), original);
    workspace.blocks_selection = true;
    assert_eq!(unmount(&workspace), None);
}

#[test]
fn a_routed_archive_open_cannot_race_a_pending_folder_request() {
    let fixture = Fixture::new(b"proof.txt");
    let second = Fixture::new(b"replacement.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_archive_folders(|_, _, _, _| Ok(0), no_show);
    workspace.dispatch_command(WorkspaceCommand::OpenAsFolder, &context);
    let generation = workspace.generation;
    workspace.open_routed_archive(second.path.clone(), &context);
    assert_eq!(generation, workspace.generation);
    finish_opening(&mut workspace);
    assert_eq!(
        workspace.document.as_ref().unwrap().source.path(),
        fixture.path
    );
}

#[test]
fn the_folder_action_runs_for_a_new_window_and_an_existing_document() {
    let fixture = Fixture::new(b"proof.txt");
    let context = egui::Context::default();
    let action = crate::ArchiveFileAction::OpenAsFolder;
    for warm in [false, true] {
        let mut workspace = if warm {
            opened_workspace(&fixture, &context)
        } else {
            ArchiveWorkspace::default()
        };
        workspace.set_archive_folders(
            |path, expected, check, _| {
                assert!(path.is_file());
                assert_eq!(expected.unwrap().1, Some("zip@0"));
                check()?;
                Ok(0)
            },
            no_show,
        );
        if warm {
            workspace.file_manager_action_on_owned_archive(&fixture.path, action, &context);
        } else {
            workspace.open_for_file_manager(fixture.path.clone(), action, &context);
            finish_job(&mut workspace);
            workspace.poll_background(&context);
        }
        finish_opening(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        assert!(
            workspace.status.contains("read-only"),
            "{}",
            workspace.status
        );
        assert!(workspace.file_manager_action.is_none());
        assert_eq!(
            workspace.archive_window_paths().next(),
            Some(fixture.path.as_path())
        );
    }
}

#[test]
fn opening_as_a_folder_from_a_file_manager_preserves_staged_edits() {
    let fixture = Fixture::new(b"proof.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    workspace.set_archive_folders(|_, _, _, _| panic!("the helper started"), no_show);
    workspace.file_manager_action_on_owned_archive(
        &fixture.path,
        crate::ArchiveFileAction::OpenAsFolder,
        &context,
    );
    assert!(workspace.has_unsaved_changes());
    assert!(workspace.error.as_deref().unwrap().contains("staged"));
    assert!(!workspace.file_job_active());
}

#[cfg(target_os = "linux")]
mod protection {
    use super::super::archive_passwords::{corpus, prompt};
    use super::super::temporary_copies::script_alerts;
    use super::*;
    use crate::lifecycle::NativeAlertAnswer::{Action, Cancel};
    use arcforge_platform_fs::archive_folders::MountOutcome;

    fn protected_zip() -> Fixture {
        let fixture = Fixture::new(b"unused.txt");
        fs::write(&fixture.path, corpus::corpus("7zip-aes256.zip")).unwrap();
        fixture
    }

    fn settle(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        loop {
            workspace.service_native_picker(&NoNativeParent, context);
            workspace.poll();
            if !workspace.archive_folders.busy() {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "folder prompt did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
    }

    #[test]
    fn encrypted_contents_stay_locked_by_default_and_cancel_publishes_nothing() {
        let fixture = protected_zip();
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        workspace.set_archive_folders(|_, _, _, _| Ok(3), no_show);
        workspace.set_protected_folder_action(|_, _, _, _| panic!("credentials not offered"));
        let questions = script_alerts(&mut workspace, &[Cancel, Action(0), Action(1)]);
        let prompts = prompt(&mut workspace, &[None]);
        for status in ["canceled", "3 entries omitted", "canceled"] {
            workspace.dispatch_command(WorkspaceCommand::OpenAsFolder, &context);
            assert!(workspace.native_alert_pending());
            assert!(!workspace.can_open_as_folder());
            settle(&mut workspace, &context);
            assert!(workspace.error.is_none(), "{:?}", workspace.error);
            assert!(workspace.status.contains(status), "{}", workspace.status);
        }
        let alerts = questions.lock().unwrap();
        assert_eq!(alerts.len(), 3);
        assert_eq!(alerts[0].default_label(), "Keep Files Locked");
        assert_eq!(alerts[0].actions[1].label, "Unlock for This Folder…");
        assert!(alerts[0].detail.contains("thumbnails"));
        assert_eq!(prompts.lock().unwrap().len(), 1);
    }

    #[test]
    fn mount_retry_requires_another_answer_and_never_remembers_a_password() {
        let fixture = protected_zip();
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        workspace.set_archive_folders(|_, _, _, _| panic!("opening without consent"), no_show);
        workspace.set_protected_folder_action(|path, (revision, format), password, check| {
            assert!(path.is_file());
            assert!(!revision.is_empty());
            assert_eq!(format, Some("zip@0"));
            check()?;
            match password {
                "miss" => Ok(MountOutcome::WrongPassword),
                "for this view" => Ok(MountOutcome::Opened { omitted: 0 }),
                _ => panic!("unexpected handoff"),
            }
        });
        let alerts = script_alerts(&mut workspace, &[Action(1), Cancel]);
        let prompts = prompt(
            &mut workspace,
            &[Some(("miss", "")), Some(("for this view", ""))],
        );
        workspace.dispatch_command(WorkspaceCommand::OpenAsFolder, &context);
        settle(&mut workspace, &context);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        assert!(workspace.status.contains("Unmount"), "{}", workspace.status);
        assert!(!workspace.status.contains("for this view"));
        assert_eq!(
            workspace
                .document
                .as_ref()
                .unwrap()
                .source
                .password_status(),
            arcforge_core::archive::PasswordStatus::Missing
        );
        workspace.dispatch_command(WorkspaceCommand::OpenAsFolder, &context);
        settle(&mut workspace, &context);
        assert_eq!(alerts.lock().unwrap().len(), 2);
        let asked = prompts.lock().unwrap();
        assert_eq!(asked.len(), 2);
        assert!(!asked[0].retry && asked[1].retry);
        assert!(
            asked
                .iter()
                .all(|q| q.remember.is_none() && q.confirm.is_none() && q.aids.is_none())
        );
    }

    #[test]
    fn protected_names_default_to_cancel_and_a_stale_question_cannot_unlock_a_new_archive() {
        let fixture = protected_zip();
        let context = egui::Context::default();
        let mut doc = fixture.document();
        Arc::get_mut(&mut doc).unwrap().properties.header_encrypted = Some(true);
        let mut workspace = ArchiveWorkspace {
            document: Some(doc),
            ..Default::default()
        };
        workspace.set_archive_folders(|_, _, _, _| panic!("name disclosure"), no_show);
        workspace.set_protected_folder_action(|_, _, _, _| panic!("stale choice"));
        let alerts = script_alerts(&mut workspace, &[Cancel, Action(0)]);
        let prompts = prompt(&mut workspace, &[]);
        assert_eq!(file_command(&workspace), Some(true));
        workspace.dispatch_command(WorkspaceCommand::OpenAsFolder, &context);
        settle(&mut workspace, &context);
        {
            let asked = alerts.lock().unwrap();
            assert_eq!(asked[0].default_label(), "Cancel");
            assert_eq!(asked[0].actions.len(), 1);
            assert!(asked[0].detail.contains("names"));
        }
        workspace.dispatch_command(WorkspaceCommand::OpenAsFolder, &context);
        workspace.generation += 1;
        settle(&mut workspace, &context);
        assert_eq!(alerts.lock().unwrap().len(), 1);
        assert!(prompts.lock().unwrap().is_empty());
    }
}

#[cfg(windows)]
#[test]
fn closing_a_folder_checks_the_chosen_windows_view_again() {
    use arcforge_platform_fs::archive_folders::{MountKey, MountedArchive};
    let mut workspace = ArchiveWorkspace::default();
    let context = egui::Context::default();
    workspace.set_archive_folders(|_, _, _, _| unreachable!(), no_show);
    workspace.set_windows_folder_session(
        || {
            vec![MountedArchive {
                key: MountKey {
                    id: 27,
                    path: r"C:\Archives\Test.zip".into(),
                },
                label: "Test.zip".into(),
            }]
        },
        |_, _| Err("The archive folder was replaced.".into()),
        |_| panic!("never close a stale folder"),
    );
    workspace.poll();
    let old = workspace.archive_folders.mounts[0].key.clone();
    workspace.dispatch_command(WorkspaceCommand::UnmountArchive(old), &context);
    finish_opening(&mut workspace);
    assert_eq!(
        workspace.error.as_deref(),
        Some("The archive folder was replaced.")
    );
}

#[test]
fn archive_folder_titles_preserve_names_and_disambiguate_case_variants() {
    use arcforge_platform_fs::archive_folders::{MountKey, MountedArchive};
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_archive_folders(|_, _, _, _| unreachable!(), no_show);
    workspace.archive_folders.mounts = [
        ("Field Guide.zip", "mount-1"),
        ("Field Notes.zip", "mount-2"),
        ("Field guide.zip", "mount-3"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (name, leaf))| MountedArchive {
        label: name.into(),
        key: MountKey {
            id: i as u64 + 1,
            path: std::path::Path::new("Archives").join(leaf),
        },
    })
    .collect();
    let menus = workspace.desktop_menus();
    let MenuEntry::Submenu { entries, .. } = &menus[0] else {
        panic!("no File menu")
    };
    let titles = entries
        .iter()
        .filter_map(|entry| match entry {
            MenuEntry::Submenu { entries, .. } => Some(entries),
            _ => None,
        })
        .flatten()
        .filter_map(|entry| match entry {
            MenuEntry::Submenu { title, entries, .. }
                if entries.iter().any(|entry| {
                    matches!(
                        entry,
                        MenuEntry::Item {
                            command: MenuCommand::Workspace(WorkspaceCommand::OpenMountedFolder(_)),
                            ..
                        }
                    )
                }) =>
            {
                Some(title.as_str())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        titles,
        [
            "Field Guide.zip — mount-1",
            "Field Notes.zip",
            "Field guide.zip — mount-3"
        ]
    );
}
