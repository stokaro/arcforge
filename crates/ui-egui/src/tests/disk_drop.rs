use super::*;

#[derive(Debug)]
struct DiskFile(PathBuf);

impl egui::DroppedFile for DiskFile {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        panic!("desktop drops provide paths, not in-memory archive contents")
    }
}

pub(super) fn drop_from_disk(
    workspace: &mut ArchiveWorkspace,
    context: &egui::Context,
    files: impl IntoIterator<Item = PathBuf>,
) {
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1050.0, 680.0),
            )),
            dropped_files: files
                .into_iter()
                .map(|path| Arc::new(DiskFile(path)) as egui::DroppedFileHandle)
                .collect(),
            ..Default::default()
        },
        |ui| workspace.show(ui),
    );
    output.textures_delta.clear();
    finish_job(workspace);
}

fn record_alerts(
    workspace: &mut ArchiveWorkspace,
    answer: NativeAlertAnswer,
) -> Arc<std::sync::Mutex<Vec<NativeAlert>>> {
    let alerts = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = alerts.clone();
    workspace.set_native_alerts(Box::new(move |alert, _| {
        record.lock().unwrap().push(alert);
        Box::pin(std::future::ready(answer.clone()))
    }));
    alerts
}

#[test]
fn dropping_an_archive_asks_before_replacing_the_open_document_or_adding_inputs() {
    let fixture = Fixture::new(b"guide.txt");
    let incoming = Fixture::new(b"replacement.txt");
    let path = incoming.directory.join("incoming.zip");
    fs::rename(&incoming.path, &path).unwrap();
    let source_bytes = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let alerts = record_alerts(&mut workspace, NativeAlertAnswer::Cancel);

    drop_from_disk(&mut workspace, &context, [path]);
    workspace.service_native_picker(&NoNativeParent, &context);

    let alerts = alerts.lock().unwrap();
    let alert = alerts.first().expect("the drop must ask for an action");
    assert_eq!(
        alert
            .actions
            .iter()
            .map(|action| action.label.as_ref())
            .collect::<Vec<_>>(),
        ["Open Archive", "Add to Archive"]
    );
    assert_eq!(alert.dismiss, Dismiss::Cancel);
    assert!(alert.question.contains("incoming.zip"));
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        fixture.path
    );
    assert!(!workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), source_bytes);
}

#[test]
fn opening_a_dropped_archive_without_an_extension_checks_unsaved_changes() {
    let fixture = Fixture::new(b"guide.txt");
    let incoming = Fixture::new(b"replacement.txt");
    let path = incoming.directory.join("incoming");
    fs::rename(&incoming.path, &path).unwrap();
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.edit(EditAction::Comment("An unsaved note".into()), &context);
    finish_job(&mut workspace);
    let alerts = record_alerts(&mut workspace, NativeAlertAnswer::Action(0));

    drop_from_disk(&mut workspace, &context, [path.clone()]);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(
        asked(&workspace).map(|(transition, _)| transition),
        Some(Transition::Open(path.clone()))
    );
    assert!(workspace.has_staged_edits());
    assert_eq!(alerts.lock().unwrap()[0].actions[0].label, "Open Archive");
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        fixture.path
    );
    workspace.answer_transition(Decision::Proceed, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.document.as_ref().unwrap().snapshot.path(), path);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn adding_a_dropped_archive_stages_it_as_one_file_after_the_existing_review() {
    let fixture = Fixture::new(b"guide.txt");
    let incoming = Fixture::new(b"replacement.txt");
    let path = incoming.directory.join("incoming.zip");
    fs::rename(&incoming.path, &path).unwrap();
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let alerts = record_alerts(&mut workspace, NativeAlertAnswer::Action(1));

    drop_from_disk(&mut workspace, &context, [path]);
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert_eq!(alerts.lock().unwrap().len(), 1);
    assert!(workspace.add_review.is_some());
    assert!(!workspace.has_staged_edits());
    workspace.answer_add_alert(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert!(workspace.has_staged_edits());
    let document = workspace.document.as_ref().unwrap();
    let paths: Vec<_> = workspace
        .rows
        .iter()
        .map(|row| row_full_path(document, *row))
        .collect();
    assert_eq!(paths, ["guide.txt", "incoming.zip"]);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn startup_opens_a_dropped_archive_and_regular_drops_keep_the_add_review() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    drop_from_disk(&mut workspace, &context, [fixture.path.clone()]);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        fixture.path
    );

    let folder = fixture.directory.join("Folder.zip");
    fs::create_dir(&folder).unwrap();
    fs::write(
        folder.join("inner.txt"),
        b"a regular file inside a directory",
    )
    .unwrap();
    let text = fixture.directory.join("plain.txt");
    fs::write(&text, b"plain data").unwrap();
    for path in [folder, text] {
        let alerts = record_alerts(&mut workspace, NativeAlertAnswer::Cancel);
        drop_from_disk(&mut workspace, &context, [path]);
        workspace.service_native_picker(&NoNativeParent, &context);
        let alerts = alerts.lock().unwrap();
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].actions[0].label, "Stage Changes");
        assert!(!workspace.has_staged_edits());
    }
}

#[test]
fn an_archive_drop_waits_for_the_contents_to_finish_updating() {
    let fixture = Fixture::new(b"guide.txt");
    let incoming = Fixture::new(b"replacement.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let alerts = record_alerts(&mut workspace, NativeAlertAnswer::Cancel);

    workspace.blocks_selection = true;
    drop_from_disk(&mut workspace, &context, [incoming.path.clone()]);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(alerts.lock().unwrap().is_empty());
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        fixture.path
    );
    workspace.blocks_selection = false;
    drop_from_disk(&mut workspace, &context, []);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(alerts.lock().unwrap()[0].actions[0].label, "Open Archive");
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        fixture.path
    );
}

#[test]
fn a_dropped_document_is_added_as_a_file_without_a_question() {
    let fixture = Fixture::new(b"guide.txt");
    let incoming = Fixture::new(b"word/document.xml");
    let path = incoming.directory.join("letter.docx");
    fs::rename(&incoming.path, &path).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let alerts = record_alerts(&mut workspace, NativeAlertAnswer::Cancel);

    drop_from_disk(&mut workspace, &context, [path.clone()]);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.drop_choice.is_none());
    assert!(
        alerts
            .lock()
            .unwrap()
            .iter()
            .all(|alert| !alert.question.starts_with("What would you like to do")),
        "only the review of the added files may ask"
    );

    // With no archive open the drop asks, as a file from the file manager.
    let mut workspace = ArchiveWorkspace::new(None);
    let alerts = record_alerts(&mut workspace, NativeAlertAnswer::Action(0));
    drop_from_disk(&mut workspace, &context, [path.clone()]);
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert_eq!(alerts.lock().unwrap().len(), 1);
    assert_eq!(workspace.document.as_ref().unwrap().snapshot.path(), path);
}

#[test]
fn native_list_drops_wait_for_review_and_ignore_late_paths() {
    let source = Fixture::new(b"guide.txt");
    let incoming = Fixture::new(b"another.txt");
    let original = fs::read(&source.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&source, &context);
    let alerts = record_alerts(&mut workspace, NativeAlertAnswer::Cancel);
    let revision = workspace.native_list_revision();
    workspace.receive_native_drop(
        revision.wrapping_sub(1),
        vec![incoming.path.clone()],
        &context,
    );
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(alerts.lock().unwrap().is_empty());
    assert!(!workspace.has_staged_edits());

    workspace.blocks_selection = true;
    workspace.receive_native_drop(revision, vec![incoming.path.clone()], &context);
    assert!(workspace.deferred_disk_drop.is_some());
    workspace.blocks_selection = false;
    workspace.resume_disk_drop(&context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    let alerts = alerts.lock().unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].actions[0].label, "Open Archive");
    assert_eq!(alerts[0].actions[1].label, "Add to Archive");
    assert!(!workspace.has_staged_edits());
    assert_eq!(fs::read(&source.path).unwrap(), original);
}
