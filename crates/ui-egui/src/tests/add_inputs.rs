use super::*;

fn choose_inputs(
    workspace: &mut ArchiveWorkspace,
    context: &egui::Context,
    command: WorkspaceCommand,
    paths: Option<Vec<PathBuf>>,
) {
    workspace.dispatch_command(command, context);
    let purpose = workspace
        .native_picker_request
        .take()
        .expect("system picker requested");
    assert!(matches!(purpose, NativePickerPurpose::Add(_)));
    workspace.native_picker = Some(PendingNativePicker {
        generation: workspace.generation,
        purpose,
        future: Box::pin(std::future::ready(Ok(paths.map(crate::Picked::paths)))),
        waker: Waker::from(Arc::new(PickerRepaint(context.clone()))),
    });
    workspace.poll_native_picker(context);
    finish_job(workspace);
}

fn select_docs(workspace: &mut ArchiveWorkspace) {
    let document = workspace.document.as_ref().unwrap();
    let index = workspace
        .rows
        .iter()
        .position(|row| {
            row.folder
                .is_some_and(|folder| &document.folders[folder] == "Docs/")
        })
        .expect("Docs folder");
    workspace.select_row(index, egui::Modifiers::NONE);
}

#[test]
#[ignore = "streams and verifies an isolated replacement above one GiB"]
fn desktop_large_replacement_can_be_saved_after_a_standard_limit_failure() {
    use arcforge_core::settings::ZipWriteProfile;

    let fixture = Fixture::new(b"unused.txt");
    let before = stored_zip_entries(&[(b"notes.txt", b"original"), (b"retained.txt", b"retained")]);
    fs::write(&fixture.path, &before).unwrap();
    let source = fixture.directory.join("notes.txt");
    let size = (1_u64 << 30) + 17;
    fs::File::create(&source).unwrap().set_len(size).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_zip_write_profile(ZipWriteProfile::Standard, &context);
    let command = WorkspaceCommand::AddFiles(UpdateMode::AddReplace);
    choose_inputs(
        &mut workspace,
        &context,
        command.clone(),
        Some(vec![source.clone()]),
    );
    let alert = workspace
        .add_review
        .as_ref()
        .unwrap()
        .native_alert(Appearance::Light, true);
    assert!(alert.detail.contains("1 skipped"));
    assert!(alert.detail.contains(&format!(
        "open {} and review",
        crate::new_archive::platform_case("ZIP Write Limits…")
    )));
    assert!(alert.actions.is_empty());
    workspace.answer_add_alert(NativeAlertAnswer::Cancel, &context);

    workspace.set_zip_write_profile(ZipWriteProfile::LargeArchives, &context);
    choose_inputs(&mut workspace, &context, command, Some(vec![source]));
    let alert = workspace
        .add_review
        .as_ref()
        .unwrap()
        .native_alert(Appearance::Light, true);
    assert!(alert.detail.contains("1 replaced"));
    assert!(alert.detail.contains("Large Archives · 16 GiB per entry"));
    workspace.answer_add_alert(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert!(workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), before);

    workspace.set_zip_write_profile(ZipWriteProfile::Standard, &context);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    assert!(workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
    let error = workspace.error.as_deref().unwrap_or_default();
    assert!(
        error.contains(&format!(
            "Review {} or",
            crate::new_archive::platform_case("ZIP Write Limits…")
        )),
        "{error}"
    );

    workspace.set_zip_write_profile(ZipWriteProfile::LargeArchives, &context);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job_with_timeout(&mut workspace, std::time::Duration::from_secs(180));
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!workspace.has_staged_edits());
    let snapshot = &workspace.document.as_ref().unwrap().snapshot;
    assert_eq!(snapshot.path(), fixture.path);
    assert_eq!(snapshot.entries[0].size, size);
    assert_eq!(snapshot.entries[1].size, 8);
}

#[test]
fn a_reviewed_sync_is_one_undo_step_and_saves_verified_payloads() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let before = fs::read(&fixture.path).unwrap();
    let disk = fixture.directory.join("inputs");
    fs::create_dir(&disk).unwrap();
    fs::write(disk.join("guide.txt"), b"guide replacement").unwrap();
    fs::write(disk.join("new.txt"), b"new content").unwrap();
    select_docs(&mut workspace);
    choose_inputs(
        &mut workspace,
        &context,
        WorkspaceCommand::AddFolder(UpdateMode::Synchronize),
        Some(vec![disk]),
    );

    assert!(workspace.add_review.is_some());
    assert!(!workspace.has_staged_edits());
    assert!(!workspace.toolbar_state().can_save);
    let review = workspace
        .add_review
        .as_ref()
        .unwrap()
        .native_alert(Appearance::Light, true);
    assert_eq!(review.question, "Synchronize Folder");
    assert!(review.detail.contains("Archive folder · Docs"));
    let rows = review.details.unwrap();
    for text in [
        "Replace · Docs/guide.txt",
        "Clears the read-only flag",
        "Remove · Docs/Images/logo.png",
        "Add · Docs/new.txt",
    ] {
        assert!(rows.contains(text), "{text}");
    }
    workspace.answer_add_alert(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.edits.files().replaced.get(&1).unwrap().size, 17);
    assert!(document.edits.files().added.contains_key("Docs/new.txt"));
    assert!(document.entry(2).is_none());
    assert!(document.entry(3).is_some());
    assert!(
        document
            .staged
            .iter()
            .any(|row| row.name.display == "Docs/new.txt")
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), before);

    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits());
    assert!(workspace.document.as_ref().unwrap().entry(2).is_some());
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    finish_job(&mut workspace);
    assert!(workspace.has_staged_edits());

    let output = fixture.directory.join("reviewed.zip");
    workspace.start_save_as(output.clone(), &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.path(), output);
    let names: Vec<_> = document
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "notes.txt",
            "Docs/guide.txt",
            "Archive/old.txt",
            "Docs/new.txt"
        ]
    );
    for (id, data) in [
        (1, b"guide replacement".as_slice()),
        (3, b"new content".as_slice()),
    ] {
        let preview = arcforge_core::archive::preview_entry(
            &document.snapshot,
            id,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(preview.bytes, data);
        assert!(preview.crc32_verified);
    }
}

#[test]
fn pending_disk_files_hide_packed_totals_until_saved() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Root/", b""),
            (b"Root/Nested/replace.txt", b"old"),
            (b"Root/Nested/keep.txt", b"saved"),
            (b"Other/item.txt", b"other"),
        ]),
    )
    .unwrap();
    let input = fixture.directory.join("replace.txt");
    let added = fixture.directory.join("added.txt");
    fs::write(&input, b"replacement").unwrap();
    fs::write(&added, b"new").unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.toggle_folder("Root/".into(), &context);
    finish_job(&mut workspace);
    workspace.select_row_key(
        &RowKey::Folder("Root/Nested/".into()),
        egui::Modifiers::NONE,
        &context,
    );
    choose_inputs(
        &mut workspace,
        &context,
        WorkspaceCommand::AddFiles(UpdateMode::AddReplace),
        Some(vec![input, added]),
    );
    workspace.answer_add_alert(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);

    let document = workspace.document.clone().unwrap();
    assert!(
        document
            .edits
            .files()
            .added
            .contains_key("Root/Nested/added.txt")
    );
    assert_eq!(document.totals.known_size(), Some(24));
    assert_eq!(document.totals.known_packed(), None, "archive packed size");
    for (name, packed) in [("Root/", None), ("Root/Nested/", None), ("Other/", Some(5))] {
        let folder = document.folders.binary_search(name).unwrap();
        let totals = document.folder_totals[folder];
        let row = ViewRow {
            entry: None,
            folder: Some(folder),
            depth: 0,
            column: None,
            enclosed: 0,
        };
        assert_eq!(
            totals.known_size(),
            Some(if packed.is_some() { 5 } else { 19 })
        );
        assert_eq!(totals.known_packed(), packed, "{name}");
        let ratio = if packed.is_some() { "100%" } else { "—" };
        assert_eq!(
            columns::cell(&document, row, Column::Ratio),
            ratio,
            "{name}"
        );
        if packed.is_none() {
            assert_eq!(columns::cell(&document, row, Column::Packed), "—", "{name}");
        }
    }

    for path in ["Root/", "Root/Nested/"] {
        workspace.select_row_key(
            &RowKey::Folder(path.into()),
            egui::Modifiers::NONE,
            &context,
        );
        assert_eq!(workspace.selected_folder.as_deref(), Some(path));
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            workspace.inspector_info(ui, &document);
        });
        output.textures_delta.clear();
        assert!(painted_text_rect(&output, "After Save").is_some(), "{path}");
        assert!(painted_text_rect(&output, "Ratio").is_none(), "{path}");
    }

    workspace.clear_selection();
    for render in [
        ArchiveWorkspace::inspector_overview,
        ArchiveWorkspace::inspector_info,
    ] {
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            render(&mut workspace, ui, &document);
        });
        output.textures_delta.clear();
        assert!(painted_text_rect(&output, "After Save").is_some());
    }

    workspace.start_save_as(fixture.directory.join("saved.zip"), &context);
    finish_job(&mut workspace);
    let saved = workspace.document.as_ref().unwrap();
    assert!(!workspace.has_staged_edits());
    assert_eq!(saved.totals.known_size(), Some(24));
    assert!(saved.totals.known_packed().is_some());
}

#[test]
fn a_canceled_picker_or_preview_keeps_all_prior_staged_edits() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.select_row(0, egui::Modifiers::NONE);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);
    let original = workspace.document.clone().unwrap();
    let input = fixture.directory.join("new.bin");
    fs::write(&input, b"new").unwrap();
    let action = WorkspaceCommand::AddFiles(UpdateMode::AddReplace);
    choose_inputs(&mut workspace, &context, action.clone(), None);
    assert!(workspace.add_review.is_none());
    assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &original));
    choose_inputs(&mut workspace, &context, action, Some(vec![input]));
    assert!(workspace.add_review.is_some());
    assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &original));
    workspace.answer_add_alert(NativeAlertAnswer::Cancel, &context);
    assert!(workspace.add_review.is_none());
    assert_eq!(workspace.status, "Your staged changes are unchanged.");
    assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &original));
    assert!(workspace.toolbar_state().can_undo);
}

#[test]
fn an_added_empty_disk_folder_has_a_row_in_both_views_and_the_change_filter() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let folder = fixture.directory.join("Empty disk folder");
    fs::create_dir(&folder).unwrap();
    choose_inputs(
        &mut workspace,
        &context,
        WorkspaceCommand::AddFolder(UpdateMode::AddReplace),
        Some(vec![folder]),
    );
    workspace.answer_add_alert(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().unwrap();
    for mode in [ViewMode::Outline, ViewMode::List] {
        for changed_only in [false, true] {
            let rows = document
                .view_rows_with(
                    "empty disk",
                    None,
                    mode,
                    &BTreeSet::new(),
                    workspace.list_order.filter(changed_only),
                    &CancellationToken::new(),
                )
                .unwrap();
            assert!(rows.iter().any(|row| {
                row.folder
                    .is_some_and(|folder| &document.folders[folder] == "Empty disk folder/")
            }));
        }
    }
}

#[test]
fn a_native_add_review_leaves_the_regular_archive_background_in_both_appearances() {
    let size = egui::vec2(840.0, 560.0);
    for (appearance, dark) in [(Appearance::Light, false), (Appearance::Dark, true)] {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = moving_workspace(&fixture, &context);
        workspace.appearance = appearance;
        crate::appearance::apply(&context, appearance);
        let input = fixture.directory.join("agenda.txt");
        fs::write(&input, b"agenda").unwrap();
        choose_inputs(
            &mut workspace,
            &context,
            WorkspaceCommand::AddFiles(UpdateMode::AddReplace),
            Some(vec![input]),
        );
        let system_dialog: crate::lifecycle::NativeAlertPresenter = Box::new(|alert, _| {
            assert_eq!(alert.question, "Add and Replace");
            assert_eq!(alert.actions[0].label, "Stage Changes");
            assert!(
                alert
                    .details
                    .as_deref()
                    .unwrap_or(&alert.detail)
                    .contains("Add · agenda.txt")
            );
            Box::pin(std::future::pending())
        });
        #[cfg(target_os = "macos")]
        workspace.set_native_input_review(system_dialog);
        #[cfg(not(target_os = "macos"))]
        workspace.set_native_alerts(system_dialog);

        for frame in [0, 1] {
            if frame == 1 {
                workspace.service_add_alert(&NoNativeParent, &context);
            }
            assert_eq!(workspace.add_confirmation_open(), frame == 1);
            let output = native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
            let below_list = egui::pos2(size.x * 0.66, size.y * 0.70);
            assert!(
                output.shapes.iter().any(|shape| {
                    shape.clip_rect.contains(below_list)
                        && matches!(&shape.shape, egui::epaint::Shape::Rect(rect) if
                            rect.rect.contains(below_list) && rect.fill == Palette::of(dark).content)
                }),
                "The {appearance:?} archive background must remain visible in frame {frame}"
            );
            assert!(painted_text_rect(&output, "notes.txt").is_some());
            for review_text in ["Add and Replace", "Stage Changes…", "agenda.txt"] {
                assert!(painted_text_rect(&output, review_text).is_none());
            }
        }
    }
}

#[test]
fn the_system_dialog_can_review_all_pages_without_staging() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let inputs = (0..7)
        .map(|index| {
            let source = fixture.directory.join(format!("disk-{index}.txt"));
            fs::write(&source, b"disk input").unwrap();
            source
        })
        .collect();
    choose_inputs(
        &mut workspace,
        &context,
        WorkspaceCommand::AddFiles(UpdateMode::AddReplace),
        Some(inputs),
    );
    let page = |workspace: &ArchiveWorkspace| {
        workspace
            .add_review
            .as_ref()
            .unwrap()
            .native_alert(Appearance::System, false)
    };
    let first = page(&workspace);
    assert!(first.detail.contains("Page 1 of 2"));
    assert!(first.detail.contains("Add · disk-0.txt"));
    assert!(!first.detail.contains("disk-6.txt"));
    assert_eq!(first.actions[1].label, "Next Page");
    workspace.answer_add_alert(NativeAlertAnswer::Action(1), &context);
    assert!(!workspace.has_staged_edits());
    let second = page(&workspace);
    assert!(second.detail.contains("Page 2 of 2"));
    assert!(second.detail.contains("Add · disk-6.txt"));
    assert_eq!(second.actions[1].label, "First Page");
    workspace.answer_add_alert(NativeAlertAnswer::Cancel, &context);
    assert_eq!(workspace.status, "The archive is unchanged.");
    assert!(!workspace.has_staged_edits());
    assert!(workspace.add_review.is_none());
}
