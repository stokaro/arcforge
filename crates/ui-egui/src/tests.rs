use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use arcforge_core::archive::{
    AppleDoubleChoice, ArchiveLimits, EntryPreviewPayload, GuessedName, local_zone, open_archive,
    reinterpret,
};

use super::jobs::{FolderTotals, SaveDestination};
use super::lifecycle::{Decision, PendingTransition, Prompt, Transition};
use super::*;
use arcforge_core::settings::ToolbarItem;

/// The transition waiting for an answer, and the alert it needs.
fn asked(workspace: &ArchiveWorkspace) -> Option<(Transition, Prompt)> {
    let pending = workspace.transition.as_ref()?;
    Some((pending.transition.clone(), pending.prompt()?))
}

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(1);

/// The deadline only ends a job that never finishes. A loaded machine can
/// take more than 10 seconds to fingerprint a 32 MiB file (#695).
pub(super) fn finish_job(workspace: &mut ArchiveWorkspace) {
    finish_job_with_timeout(workspace, std::time::Duration::from_secs(60));
}

/// Queued operations (#46) whose requests the test takes and answers
/// itself, as a job's thread would.
pub(super) struct HeldJobs {
    started: std::sync::mpsc::Receiver<(arcforge_core::jobs::JobId, Request)>,
    replies: std::sync::mpsc::Sender<crate::queue::Ended>,
    taken: std::cell::RefCell<Vec<(Ticket, arcforge_core::jobs::JobId)>>,
}

impl HeldJobs {
    /// The request of the next job that started.
    pub(super) fn try_recv(&self) -> Result<Request, std::sync::mpsc::TryRecvError> {
        let (id, request) = self.started.try_recv()?;
        self.taken.borrow_mut().push((request.ticket, id));
        Ok(request)
    }

    /// The job of the request with `ticket`.
    pub(super) fn job(&self, ticket: Ticket) -> arcforge_core::jobs::JobId {
        let taken = self.taken.borrow();
        let found = taken.iter().rev().find(|(taken, _)| *taken == ticket);
        found.expect("a job has this ticket").1
    }

    /// Do what the job's thread does with `request`, and send its reply.
    pub(super) fn run(&self, request: &Request, context: &egui::Context) {
        let progress = Arc::default();
        let report = jobs::reporter(request, &progress, context);
        let result = jobs::complete(request, &report, &Default::default());
        self.send(Reply {
            ticket: request.ticket,
            result,
        });
    }

    /// Send `reply` to the job whose request has its ticket.
    pub(super) fn send(&self, reply: Reply) {
        let id = self.job(reply.ticket);
        self.replies.send((id, reply)).unwrap();
    }
}

pub(super) fn hold_jobs(workspace: &mut ArchiveWorkspace) -> HeldJobs {
    hold_jobs_with_running_limit(workspace, 2)
}

pub(super) fn hold_jobs_with_running_limit(
    workspace: &mut ArchiveWorkspace,
    running: usize,
) -> HeldJobs {
    let (queue, started, replies) =
        crate::queue::JobQueue::for_test(arcforge_core::jobs::JobLimits { running, queued: 8 });
    workspace.operations.queue = Some(queue);
    HeldJobs {
        started,
        replies,
        taken: Default::default(),
    }
}

pub(super) fn finish_job_with_timeout(
    workspace: &mut ArchiveWorkspace,
    timeout: std::time::Duration,
) {
    let deadline = std::time::Instant::now() + timeout;
    // Queued operations (#46) count, except one that waits for an answer.
    while workspace.current.is_some() || workspace.operations.busy() {
        workspace.poll();
        assert!(
            std::time::Instant::now() < deadline,
            "archive job did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn accept_filename_review(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    finish_job(workspace);
    assert!(
        workspace
            .filename_review
            .prepared
            .as_ref()
            .is_some_and(|preview| preview.can_apply()),
        "review must be applicable: {:?}",
        workspace.error
    );
    workspace.apply_filename_review(context);
    finish_job(workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!workspace.filename_review.open);
}

#[cfg(feature = "native-capture")]
#[test]
fn filename_capture_sequence_reaches_preview_cancel_reset_remember_and_keyboard_undo_redo() {
    exercise_filename_capture_sequence(false);
}

#[cfg(feature = "native-capture")]
#[test]
fn filtered_workspace_capture_restores_the_outline_before_compacting() {
    use crate::native_capture::{ReadyScene, Scene};

    let fixture = Fixture::new(b"unused.txt");
    let bytes = stored_zip_entries(&[
        (b"Documents/", b""),
        (b"Documents/Guide.txt", b"Archive guide\n"),
        (b"Documents/Notes.txt", b"Another entry\n"),
        (b"README.txt", b"Other file\n"),
    ]);
    fs::write(&fixture.path, &bytes).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.filesystem =
        Some(FilesystemBrowser::without_platform_places(context.clone()).unwrap());
    workspace.filesystem_initialized = true;
    let snapshot = workspace.document.as_ref().unwrap().snapshot.id.clone();
    let scenes = Scene::ALL
        .windows(3)
        .find(|scenes| {
            scenes[0] == Scene::Text
                && scenes[1].name() == "159-filtered-workspace"
                && scenes[2] == Scene::CompactToolbar
        })
        .expect("filter between the wide and compact views");
    let mut frame = 0;
    for &scene in scenes {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let width = if scene == Scene::CompactToolbar {
            900.0
        } else {
            1280.0
        };
        loop {
            assert!(
                std::time::Instant::now() < deadline,
                "{scene:?}: {}",
                workspace.status
            );
            finish_job(&mut workspace);
            native_workspace_frame(
                &context,
                &mut workspace,
                egui::vec2(width, 800.0),
                frame,
                vec![],
            );
            frame += 1;
            let Some(ready) = workspace
                .prepare_native_capture(scene, &context, &fixture.path)
                .unwrap()
            else {
                continue;
            };
            let ReadyScene::Preview(preview) = ready else {
                panic!("expected preview")
            };
            assert_eq!(preview.snapshot_id, snapshot);
            assert_eq!(preview.entry_name, "Documents/Guide.txt");
            let filtered = scene == scenes[1];
            assert_eq!(workspace.applied_query, if filtered { "guide" } else { "" });
            assert_eq!(
                workspace.toolbar_state().search_query,
                workspace.applied_query
            );
            assert!(
                workspace
                    .capture_row_center("Documents/Guide.txt")
                    .is_some()
            );
            for other in ["Documents/Notes.txt", "README.txt"] {
                assert_eq!(
                    workspace.capture_row_center(other).is_some(),
                    !filtered,
                    "{scene:?}: {other}"
                );
            }
            break;
        }
    }
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
}

#[cfg(all(feature = "native-capture", target_os = "macos"))]
#[test]
fn native_filename_capture_sequence_uses_worker_gates_and_preserves_input() {
    exercise_filename_capture_sequence(true);
}

#[cfg(feature = "native-capture")]
fn exercise_filename_capture_sequence(native_review: bool) {
    use super::native_capture::{FilenameInteraction, ReadyScene, Scene};
    use std::collections::VecDeque;
    let fixture = Fixture::new(b"unused.txt");
    let source = fixture.directory.join("filename-workflow.zip");
    let original = stored_zip_entries_with_flags(&[
        (b"Group/S\x9bren.txt", b"legacy", 0),
        ("Group/café.txt".as_bytes(), b"declared", 0x0800),
        (b"Other/S\x9bren.txt", b"outside", 0),
        (b"plain.txt", b"ascii", 0),
    ]);
    fs::write(&source, &original).unwrap();
    fs::write(
        fixture.directory.join("filename-collisions.zip"),
        stored_zip_entries(&[(b"Group/A.txt", b"A"), (b"Group/a.txt", b"a")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_filename_review_attached(native_review);
    workspace.capture_filename_preferences(
        fixture
            .directory
            .join("preferences")
            .join("filename-decisions.json"),
    );
    let mut input = VecDeque::new();
    let mut frame = 0;
    for scene in [
        Scene::FilenameGroupPreview,
        Scene::FilenameCancelled,
        Scene::FilenameRemembered,
        Scene::FilenameReset,
        Scene::FilenameRestored,
        Scene::FilenameConversionPreview,
        Scene::FilenameConversionStaged,
        Scene::FilenameConversionSaved,
        Scene::FilenameCollision,
    ] {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let events = input.pop_front().into_iter().collect();
            native_workspace_frame(
                &context,
                &mut workspace,
                egui::vec2(1100.0, 760.0),
                frame,
                events,
            );
            frame += 1;
            let ready = workspace
                .prepare_filename_workflow(
                    scene,
                    &context,
                    &fixture.directory.join("workspace-demo-edited.zip"),
                )
                .unwrap_or_else(|error| panic!("{}: {error}", scene.name()));
            if let Some(ReadyScene::FilenameWorkflow(ready)) = ready {
                assert!(!ready.paths.is_empty());
                if scene == Scene::FilenameConversionStaged {
                    assert_eq!(ready.selected_folders, ["Group/"]);
                    assert!(ready.selected_ids.is_empty());
                }
                if native_review {
                    let form = workspace.native_filename_review();
                    assert_eq!(form.is_some(), ready.review_open);
                    if let Some(form) = form {
                        assert_eq!(form.can_apply, ready.can_apply);
                        if scene == Scene::FilenameCollision {
                            assert_eq!(form.summary, "2 paths reviewed · 1 conflict");
                        }
                        let preview = form.preview.expect("a ready sheet has a worker preview");
                        assert_eq!(preview.row_count(), ready.proposed_paths.len());
                        assert_eq!(
                            preview.path(0, true).as_deref(),
                            Some(ready.proposed_paths[0].2.as_str())
                        );
                    }
                }
                break;
            }
            if input.is_empty()
                && let Some(action) = workspace.capture_filename_interaction(scene, &context)
            {
                match action {
                    #[cfg(target_os = "macos")]
                    FilenameInteraction::Native(action) => {
                        workspace.answer_native_filename_review(action, &context);
                    }
                    FilenameInteraction::Click(position) => {
                        input.push_back(egui::Event::PointerMoved(position));
                        for pressed in [true, false] {
                            input.push_back(egui::Event::PointerButton {
                                pos: position,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            });
                        }
                    }
                    FilenameInteraction::Key(key, modifiers) => {
                        for pressed in [true, false] {
                            input.push_back(egui::Event::Key {
                                key,
                                physical_key: None,
                                pressed,
                                repeat: false,
                                modifiers,
                            });
                        }
                    }
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{} did not settle: {:?}; current {:?}; scope {:?}; choice {:?}",
                scene.name(),
                workspace.status,
                workspace.current,
                workspace.filename_review.scope,
                workspace.filename_review.choice
            );
            if workspace.current.is_some() {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }
    assert_eq!(fs::read(&source).unwrap(), original);
    assert!(
        fixture
            .directory
            .join("filename-workflow-utf8.zip")
            .exists()
    );
}

#[test]
fn filename_surfaces_paint_opaque_theme_backgrounds() {
    fn covers_label(
        shape: &egui::epaint::Shape,
        label: egui::Rect,
        expected: egui::Color32,
        minimum_height: f32,
    ) -> bool {
        match shape {
            egui::epaint::Shape::Rect(rect) => {
                rect.fill == expected
                    && rect.rect.height() >= minimum_height
                    && rect.rect.contains_rect(label.expand(4.0))
            }
            egui::epaint::Shape::Vec(shapes) => shapes
                .iter()
                .any(|shape| covers_label(shape, label, expected, minimum_height)),
            _ => false,
        }
    }

    for dark in [false, true] {
        let fixture = Fixture::new(b"legacy\x9b.txt");
        let context = egui::Context::default();
        configure_style(&context);
        context.set_theme(if dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
        let expected = Palette::of(dark).content;
        let mut workspace = ArchiveWorkspace {
            style_retina: Some(false),
            filename_preferences_path: None,
            ..Default::default()
        };
        workspace.set_native_toolbar_attached(true);
        workspace.open(fixture.path.clone(), &context);
        finish_job(&mut workspace);
        let mut frame = 0;
        let mut assert_surface = |workspace: &mut ArchiveWorkspace, text: &str, height: f32| {
            let mut output = None;
            for _ in 0..3 {
                output = Some(native_workspace_frame(
                    &context,
                    workspace,
                    egui::vec2(1100.0, 760.0),
                    frame,
                    vec![],
                ));
                frame += 1;
            }
            let output = output.unwrap();
            let (label, clip) = painted_text_rect(&output, text).expect("visible filename text");
            assert!(
                clip.contains_rect(label),
                "filename text must not be clipped"
            );
            assert!(
                output.shapes.iter().any(|shape| {
                    shape.clip_rect.contains_rect(label)
                        && covers_label(&shape.shape, label, expected, height)
                }),
                "{text:?} needs a padded opaque workspace background (dark={dark})"
            );
        };
        assert_surface(
            &mut workspace,
            "ArcForge had to choose how to read 1 filename.",
            24.0,
        );
        workspace.preview_filename_choice(
            filename_review::ReviewScope::Archive,
            FilenameChoice {
                encoding: Some(FilenameEncoding::Cp850),
                ..Default::default()
            },
            &context,
        );
        finish_job(&mut workspace);
        assert_surface(&mut workspace, "Filename encoding", 500.0);
        accept_filename_review(&mut workspace, &context);
        workspace.dispatch_command(WorkspaceCommand::ConvertFilenamesToUtf8, &context);
        finish_job(&mut workspace);
        assert_surface(&mut workspace, "Convert filenames to UTF-8", 500.0);
    }
}

#[test]
fn filename_review_preserves_active_policy_selection_and_edits_until_apply() {
    use super::filename_review::ReviewScope;
    let fixture = Fixture::new(b"unused");
    let original = stored_zip_entries(&[
        (b"Group/S\x9bren.txt", b"legacy"),
        (b"Group/plain.txt", b"ascii"),
        (b"Other/S\x9bren.txt", b"other"),
        (b"delete.txt", b"delete"),
    ]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.edit(
        EditAction::Delete {
            ids: BTreeSet::from([3]),
            folders: BTreeSet::new(),
            staged: BTreeSet::new(),
        },
        &context,
    );
    finish_job(&mut workspace);
    workspace.selected_folders = BTreeSet::from(["Group/".into()]);
    workspace.selected_folder = Some("Group/".into());
    let active = workspace.document.clone().unwrap();
    let choice = FilenameChoice {
        encoding: Some(FilenameEncoding::Cp850),
        ..FilenameChoice::default()
    };
    workspace.preview_filename_choice(ReviewScope::Selection, choice, &context);
    finish_job(&mut workspace);
    assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &active));
    assert_eq!(workspace.policy, FilenamePolicy::default());
    assert_eq!(
        workspace.selected_folders,
        BTreeSet::from(["Group/".into()])
    );
    let super::filename_review::PreparedChange::Interpretation(preview) =
        &workspace.filename_review.prepared.as_ref().unwrap().change
    else {
        panic!("interpretation preview");
    };
    assert_eq!(
        preview
            .rows
            .iter()
            .map(|row| row.entry_id)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([0, 1])
    );
    assert_eq!(
        preview
            .rows
            .iter()
            .find(|row| row.entry_id == 0)
            .unwrap()
            .proposed_path,
        "Group/Søren.txt"
    );
    workspace.cancel_filename_review();
    assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &active));
    assert_eq!(workspace.selected_folder.as_deref(), Some("Group/"));
    assert_eq!(
        workspace.document.as_ref().unwrap().edits.removed,
        BTreeSet::from([3])
    );
    workspace.preview_filename_choice(ReviewScope::Selection, choice, &context);
    accept_filename_review(&mut workspace, &context);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.entry(0).unwrap().name.display, "Group/Søren.txt");
    assert_eq!(
        document.entry(2).unwrap().name.state,
        NameState::Provisional
    );
    assert_eq!(
        workspace.selected_folders,
        BTreeSet::from(["Group/".into()])
    );
    assert!(workspace.selected_entries.is_empty());
    assert_eq!(document.edits.removed, BTreeSet::from([3]));
    assert!(workspace.toolbar_state().dirty);
    workspace.preview_filename_choice(ReviewScope::Archive, FilenameChoice::default(), &context);
    accept_filename_review(&mut workspace, &context);
    assert_eq!(workspace.policy, FilenamePolicy::default());
    assert_eq!(workspace.selected_folder.as_deref(), Some("Group/"));
    assert_eq!(
        workspace.document.as_ref().unwrap().edits.removed,
        BTreeSet::from([3])
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

/// Another encoding can rename a folder. Its row stays selected and open
/// under the new name, and the files in a closed folder are never selected in
/// its place (#726).
#[test]
fn folders_stay_selected_open_and_shown_when_an_encoding_renames_them() {
    use super::filename_review::ReviewScope;
    let fixture = Fixture::new(b"unused");
    let bytes = stored_zip_entries(&[
        (b"S\x9br/a.txt", b"a"),
        (b"S\x9br/In\x9b/b.txt", b"b"),
        (b"plain/c.txt", b"c"),
    ]);
    fs::write(&fixture.path, bytes).unwrap();
    let context = egui::Context::default();
    let choice = |encoding| FilenameChoice {
        encoding: Some(encoding),
        ..FilenameChoice::default()
    };
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let apply = |workspace: &mut ArchiveWorkspace, encoding| {
        workspace.preview_filename_choice(ReviewScope::Archive, choice(encoding), &context);
        accept_filename_review(workspace, &context);
    };
    let folder = |path: &str| BTreeSet::from([path.to_owned()]);
    apply(&mut workspace, FilenameEncoding::Cp437);

    // A closed folder and another row.
    workspace.selected_folders = BTreeSet::from(["S¢r/".into(), "plain/".into()]);
    apply(&mut workspace, FilenameEncoding::Cp850);
    assert_eq!(
        workspace.selected_folders,
        BTreeSet::from(["Sør/".into(), "plain/".into()])
    );
    assert!(workspace.selected_entries.is_empty());

    // An open folder and a file in it.
    workspace.toggle_folder("Sør/".into(), &context);
    finish_job(&mut workspace);
    workspace.selected_folders.clear();
    workspace.selected_entries = BTreeSet::from([0]);
    apply(&mut workspace, FilenameEncoding::Cp437);
    assert_eq!(workspace.expanded_folders, folder("S¢r/"));
    assert_eq!(workspace.selected_entries, BTreeSet::from([0]));
    assert!(workspace.selected_folders.is_empty());

    // The folder the list shows.
    workspace.selected_entries.clear();
    workspace.navigate(Some("S¢r/In¢/".into()), &context);
    finish_job(&mut workspace);
    apply(&mut workspace, FilenameEncoding::Cp850);
    assert_eq!(workspace.folder.as_deref(), Some("Sør/Inø/"));
    assert_eq!(workspace.applied_folder, workspace.folder);
}

/// Names in an unknown encoding do not stop an extraction. Its result says how
/// they were read, and offers to read them in another encoding (#1156).
#[test]
fn an_extraction_asks_nothing_about_names_and_offers_another_encoding() {
    let fixture = Fixture::new(b"S\x9bren.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.open_extraction(ExtractionScope::All);
    assert!(!workspace.filename_review.open);
    assert_eq!(
        workspace.native_picker_request.take(),
        Some(NativePickerPurpose::ExtractionParent {
            scope: ExtractionScope::All,
            keep_name: false
        })
    );
    let mut report = extraction_report(ExtractionStatus::Completed);
    let shown = |workspace: &mut ArchiveWorkspace, report: &ExtractionReport| {
        let alerts = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let recorded = alerts.clone();
        workspace.extraction = ExtractionDialog {
            open: true,
            state: ExtractionState::Finished(Ok(Box::new(report.clone()))),
            ..Default::default()
        };
        workspace.set_native_alerts(Box::new(move |alert, _| {
            let answer = match alert.actions.len() {
                2 => NativeAlertAnswer::Action(1),
                _ => NativeAlertAnswer::Cancel,
            };
            recorded.borrow_mut().push(alert);
            Box::pin(std::future::ready(answer))
        }));
        workspace.service_native_picker(&NoNativeParent, &context);
        alerts.take().pop().unwrap()
    };
    let alert = shown(&mut workspace, &report);
    assert_eq!(alert.actions.len(), 1, "nothing was guessed");
    assert!(!workspace.filename_review.open);

    report.guessed_names = vec![GuessedName {
        entry_id: 0,
        path: "S¢ren.txt".into(),
        encoding: Some(FilenameEncoding::Cp437),
        two_names: false,
    }];
    let alert = shown(&mut workspace, &report);
    assert!(
        alert.detail.contains(
            "The archive does not specify the encoding for 1 filename. ArcForge used CP437"
        ),
        "{}",
        alert.detail
    );
    let choose = if cfg!(windows) {
        "Choose encoding…"
    } else {
        "Choose Encoding…"
    };
    assert_eq!(alert.actions[1].label, choose);
    assert!(!workspace.extraction.open);
    assert!(workspace.filename_review.open);
}

/// Another program gets a file with a name, so there the user decides.
#[test]
fn opening_a_file_requires_an_explicit_choice_for_its_name() {
    let fixture = Fixture::new(b"S\x9bren.txt");
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    let chooser = |workspace: &ArchiveWorkspace| {
        workspace.open_with_chooser.is_some()
            || workspace.native_picker_request == Some(NativePickerPurpose::Application(0))
    };
    workspace.open_file_in(0, open_file::OpenTarget::Chooser, &context);
    assert!(!chooser(&workspace));
    finish_job(&mut workspace);
    workspace.pump_filename_review(&context);
    finish_job(&mut workspace);
    assert!(workspace.filename_review.open);
    assert!(
        !workspace
            .filename_review
            .prepared
            .as_ref()
            .unwrap()
            .can_place()
    );
    workspace.apply_filename_review(&context);
    assert!(
        workspace.current.is_none(),
        "Automatic is not a generic Continue for pathname creation"
    );
    workspace.filename_review.choice = FilenameChoice {
        encoding: Some(FilenameEncoding::Utf8),
        ..FilenameChoice::default()
    };
    workspace.filename_review.choice_changed = true;
    workspace.filename_review.needs_preview = true;
    workspace.pump_filename_review(&context);
    finish_job(&mut workspace);
    assert!(
        !workspace
            .filename_review
            .prepared
            .as_ref()
            .unwrap()
            .can_apply()
    );
    workspace.apply_filename_review(&context);
    assert!(!chooser(&workspace));
    workspace.filename_review.choice = FilenameChoice {
        encoding: Some(FilenameEncoding::Cp437),
        ..FilenameChoice::default()
    };
    workspace.filename_review.choice_changed = true;
    workspace.filename_review.needs_preview = true;
    workspace.pump_filename_review(&context);
    accept_filename_review(&mut workspace, &context);
    workspace.pump_filename_review(&context);
    finish_job(&mut workspace);
    workspace.pump_filename_review(&context);
    assert!(chooser(&workspace));
    assert!(!workspace.filename_review.open);
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .entry(0)
            .unwrap()
            .name
            .state,
        NameState::Resolved
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn remembered_filename_choices_reopen_and_forget_without_becoming_edits() {
    use super::filename_review::ReviewScope;
    let fixture = Fixture::new(b"S\x9bren.txt");
    let original = fs::read(&fixture.path).unwrap();
    let preferences = fixture
        .directory
        .join("private-preferences")
        .join("filenames.json");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        filename_preferences_path: Some(preferences.clone()),
        ..Default::default()
    };
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.preview_filename_choice(
        ReviewScope::Archive,
        FilenameChoice {
            encoding: Some(FilenameEncoding::Cp850),
            ..FilenameChoice::default()
        },
        &context,
    );
    finish_job(&mut workspace);
    assert!(
        !preferences.exists(),
        "preview cannot persist an unaccepted decision"
    );
    workspace.filename_review.remember = true;
    accept_filename_review(&mut workspace, &context);
    assert!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .filename_preferences
            .active
    );
    assert!(!workspace.toolbar_state().dirty);
    workspace.close_document();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .entry(0)
            .unwrap()
            .name
            .display,
        "Søren.txt"
    );
    assert!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .filename_preferences
            .active
    );
    workspace.forget_filename_decisions(&context);
    assert!(
        workspace.current.is_some(),
        "forget is performed by the archive worker"
    );
    finish_job(&mut workspace);
    assert!(
        !workspace
            .document
            .as_ref()
            .unwrap()
            .filename_preferences
            .recorded
    );
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .entry(0)
            .unwrap()
            .name
            .display,
        "Søren.txt"
    );
    assert!(!workspace.toolbar_state().dirty);
    workspace.close_document();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .entry(0)
            .unwrap()
            .name
            .state,
        NameState::Provisional
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn same_display_utf8_conversion_is_one_undoable_representation_edit_and_uses_save_as() {
    use super::filename_review::ReviewScope;
    let fixture = Fixture::new(b"S\x9bren.txt");
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    workspace.preview_filename_choice(
        ReviewScope::Archive,
        FilenameChoice {
            encoding: Some(FilenameEncoding::Cp850),
            ..FilenameChoice::default()
        },
        &context,
    );
    accept_filename_review(&mut workspace, &context);
    let id = workspace.document.as_ref().unwrap().snapshot.id.clone();
    workspace.dispatch_command(WorkspaceCommand::ConvertFilenamesToUtf8, &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits());
    accept_filename_review(&mut workspace, &context);
    assert_eq!(
        workspace.document.as_ref().unwrap().edits.converted_count(),
        1
    );
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .entry(0)
            .unwrap()
            .name
            .display,
        "Søren.txt"
    );
    assert!(workspace.toolbar_state().can_save_as);
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits());
    assert_eq!(workspace.document.as_ref().unwrap().snapshot.id, id);
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.document.as_ref().unwrap().edits.converted_count(),
        1
    );
    workspace.preview_filename_choice(ReviewScope::Archive, FilenameChoice::default(), &context);
    accept_filename_review(&mut workspace, &context);
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .entry(0)
            .unwrap()
            .name
            .display,
        "Søren.txt",
        "later reading decisions do not change staged conversion intent"
    );
    workspace.request_save_as();
    assert_eq!(
        workspace.native_picker_request.take(),
        Some(NativePickerPurpose::SaveAs)
    );
    let output = fixture.directory.join("utf8.zip");
    workspace.start_save_as(output.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.path(), output);
    assert_eq!(document.entry(0).unwrap().name.display, "Søren.txt");
    assert_eq!(
        document.entry(0).unwrap().name.provenance,
        NameProvenance::DeclaredUtf8
    );
    assert_ne!(document.entry(0).unwrap().flags & 0x0800, 0);
    assert_ne!(document.entry(0).unwrap().local_flags & 0x0800, 0);
    assert!(!workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn zip64_workspace_renames_and_saves_through_the_regular_edit_worker() {
    let fixture = Fixture::new(b"before.txt");
    let hex: String = include_str!("../../../tests/fixtures/python-zip64.hex")
        .split_whitespace()
        .collect();
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    fs::write(&fixture.path, &bytes).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    let state = workspace.toolbar_state();
    assert!(state.can_preview && state.can_extract_all && state.can_extract_selected);
    assert!(state.can_delete && state.can_rename && state.can_new_folder);
    assert!(!state.can_save_as && !state.can_save);
    workspace.dispatch_command(WorkspaceCommand::RenameSelected, &context);
    let rename = workspace.inline_rename.as_mut().expect("rename field");
    rename.text = "renamed.txt".into();
    workspace.finish_inline_rename(&context, true);
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().dirty);
    let output = fixture.directory.join("copy.zip");
    workspace.start_save_as(output.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.path(), output);
    assert_eq!(document.entry(0).unwrap().name.display, "renamed.txt");
    assert!(!workspace.toolbar_state().dirty);
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
}

#[test]
fn editing_keeps_source_ids_and_guards_old_contents_until_save_as_succeeds() {
    let fixture = Fixture::new(b"replaced.txt");
    let original = stored_zip_entries(&[
        (b"proof.txt", b"keep"),
        (b"folder/drop.txt", b"drop"),
        (b"folder/also-drop.txt", b"drop"),
    ]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let snapshot = workspace.document.as_ref().unwrap().snapshot.id.clone();
    let folder = workspace
        .rows
        .iter()
        .position(|row| row.folder.is_some())
        .unwrap();
    workspace.select_row(folder, egui::Modifiers::NONE);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);
    let doc = workspace.document.as_ref().unwrap();
    assert_eq!(doc.edits.removed, BTreeSet::from([1, 2]));
    assert_eq!(doc.snapshot.id, snapshot);
    assert!(doc.entry(0).is_some());
    assert!(doc.entry(1).is_none());
    assert_eq!(workspace.rows.len(), 1);
    assert!(workspace.toolbar_state().can_save_as);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);

    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(!workspace.toolbar_state().dirty);
    assert!(workspace.toolbar_state().can_redo);
    assert_eq!(workspace.document.as_ref().unwrap().totals.entries, 3);
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().dirty);

    workspace.close(&context);
    assert_eq!(
        asked(&workspace),
        Some((Transition::CloseArchive, Prompt::SaveChanges))
    );
    workspace.answer_transition(Decision::Cancel, &context);
    let replacement = fixture.directory.join("another.zip");
    workspace.open(replacement.clone(), &context);
    assert_eq!(
        asked(&workspace),
        Some((Transition::Open(replacement), Prompt::SaveChanges))
    );
    workspace.answer_transition(Decision::Cancel, &context);
    assert!(workspace.hold_window_close());
    assert_eq!(
        asked(&workspace),
        Some((Transition::CloseWindow, Prompt::SaveChanges))
    );
    workspace.answer_transition(Decision::Cancel, &context);
    assert!(workspace.toolbar_state().dirty);

    let existing = fixture.directory.join("existing.zip");
    fs::write(&existing, b"other file").unwrap();
    // A file created after the native panel returned a free name is refused.
    workspace.start_save(SaveDestination::NewFile(existing.clone()), &context);
    assert!(!workspace.toolbar_state().can_open);
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().dirty);
    assert!(
        workspace
            .error
            .as_deref()
            .is_some_and(|error| error.contains("already exists"))
    );
    assert_eq!(fs::read(existing).unwrap(), b"other file");
    let output = fixture.directory.join("edited.zip");
    workspace.start_save_as(output.clone(), &context);
    finish_job(&mut workspace);
    let doc = workspace.document.as_ref().unwrap();
    assert_eq!(doc.snapshot.path(), output);
    assert_eq!(doc.snapshot.entries[0].name.display, "proof.txt");
    assert_eq!(doc.snapshot.entries.len(), 1);
    assert_ne!(doc.snapshot.id, snapshot);
    assert!(!workspace.toolbar_state().dirty);
    assert!(!workspace.toolbar_state().can_undo);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

/// Opens a two-entry archive and stages the deletion of `folder/drop.txt`.
fn workspace_with_staged_deletion(fixture: &Fixture, context: &egui::Context) -> ArchiveWorkspace {
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"proof.txt", b"keep"), (b"drop.txt", b"drop")]),
    )
    .unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), context);
    finish_job(&mut workspace);
    let row = workspace
        .rows
        .iter()
        .position(|row| row.entry == Some(1))
        .unwrap();
    workspace.select_row(row, egui::Modifiers::NONE);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, context);
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().dirty);
    workspace
}

#[test]
fn save_replaces_the_opened_archive_and_starts_a_clean_generation() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let before = workspace.document.as_ref().unwrap().snapshot.id.clone();
    let state = workspace.toolbar_state();
    assert!(state.can_save && state.can_save_as);

    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    assert!(
        workspace.native_picker_request.is_none(),
        "Save needs no panel"
    );
    // The save owns the document generation until its terminal result: no
    // newer edit can start, so the clean state belongs to the saved edits.
    let state = workspace.toolbar_state();
    assert!(!state.can_open && !state.can_delete && !state.can_undo && !state.can_save);
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.path(), fixture.path);
    assert_ne!(document.snapshot.id, before);
    assert_eq!(document.snapshot.entries.len(), 1);
    assert_eq!(document.snapshot.entries[0].name.display, "proof.txt");
    let state = workspace.toolbar_state();
    assert!(!state.dirty && !state.can_undo && !state.can_save);
    assert_eq!(workspace.status, "Saved fixture.zip · 1 removed");

    // The replacement is an ordinary archive that reopens with the same entry.
    let reopened = fixture.document();
    assert_eq!(reopened.snapshot.entries.len(), 1);
    let staged: Vec<_> = fs::read_dir(&fixture.directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(staged, [std::ffi::OsString::from("fixture.zip")]);
}

#[test]
fn save_as_replaces_the_existing_file_after_a_native_review() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();
    let existing = fixture.directory.join("existing.zip");
    fs::write(&existing, b"older file").unwrap();

    workspace.start_save_as(existing.clone(), &context);
    wait_for_save_review(&mut workspace);
    assert_eq!(fs::read(&existing).unwrap(), b"older file");
    workspace.answer_save_review(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        existing
    );
    assert!(!workspace.toolbar_state().dirty);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_ne!(fs::read(&existing).unwrap(), b"older file");
}

/// A RAR 5 archive official RAR wrote, with three files, opened in a
/// workspace from the fixture's folder.
fn opened_rar(fixture: &Fixture, context: &egui::Context) -> (ArchiveWorkspace, PathBuf) {
    let path = fixture.directory.join("fixture.rar");
    fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/rars/rar50/multifile.rar"
        ),
        &path,
    )
    .unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path.clone(), context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    (workspace, path)
}

fn entry_names(workspace: &ArchiveWorkspace) -> Vec<String> {
    workspace
        .document
        .as_ref()
        .unwrap()
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.clone())
        .collect()
}

fn select_entry(workspace: &mut ArchiveWorkspace, name: &str) {
    let index = workspace
        .document
        .as_ref()
        .unwrap()
        .snapshot
        .entries
        .iter()
        .position(|entry| entry.name.display == name)
        .unwrap();
    let row = workspace
        .rows
        .iter()
        .position(|row| row.entry == Some(index))
        .unwrap();
    workspace.select_row(row, egui::Modifiers::NONE);
}

#[test]
fn a_rar_entry_is_deleted_and_saved_in_place() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, path) = opened_rar(&fixture, &context);
    assert_eq!(
        entry_names(&workspace),
        ["hello.txt", "tiny.txt", "random_4k.bin"]
    );
    select_entry(&mut workspace, "tiny.txt");
    let state = workspace.toolbar_state();
    assert!(state.can_delete && !state.dirty && !state.can_save);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);
    let state = workspace.toolbar_state();
    assert!(state.dirty && state.can_save && state.can_save_as);

    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    assert!(workspace.native_picker_request.is_none());
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    // The fixture has no recovery record, so nothing checked the two files
    // the save copied without decoding.
    assert_eq!(
        workspace.status,
        "Saved fixture.rar · 1 removed · 2 kept files copied unchecked"
    );
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.path(), path);
    assert_eq!(document.snapshot.capabilities().format.id, "rar");
    assert_eq!(entry_names(&workspace), ["hello.txt", "random_4k.bin"]);
    let state = workspace.toolbar_state();
    assert!(!state.dirty && !state.can_undo && !state.can_save);

    // The saved file is an ordinary RAR archive, and nothing else is left
    // beside it.
    let reopened = open_archive(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let names: Vec<_> = reopened
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert_eq!(names, ["hello.txt", "random_4k.bin"]);
    let mut files: Vec<_> = fs::read_dir(&fixture.directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    files.sort();
    assert_eq!(files, ["fixture.rar", "fixture.zip"]);
}

#[test]
fn a_rar_save_as_over_an_existing_file_waits_for_the_native_review() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, path) = opened_rar(&fixture, &context);
    let original = fs::read(&path).unwrap();
    select_entry(&mut workspace, "hello.txt");
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);
    let existing = fixture.directory.join("existing.rar");
    fs::write(&existing, b"older file").unwrap();

    workspace.start_save_as(existing.clone(), &context);
    wait_for_save_review(&mut workspace);
    assert_eq!(fs::read(&existing).unwrap(), b"older file");
    assert_eq!(workspace.status, "Review the RAR metadata before saving.");
    workspace.answer_save_review(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        existing
    );
    assert_eq!(entry_names(&workspace), ["tiny.txt", "random_4k.bin"]);
    assert!(!workspace.toolbar_state().dirty);
    assert_eq!(fs::read(&path).unwrap(), original);
}

/// A self-extracting RAR (#423) opens like the archive alone, and Info
/// says that it is self-extracting and where the archive starts.
#[test]
fn a_self_extracting_rar_opens_and_info_shows_where_the_archive_starts() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let path = fixture.directory.join("setup.exe");
    // The first bytes of a Windows program, not a RAR self-extractor module.
    let mut bytes = b"MZ".to_vec();
    bytes.resize(4_096, 0x90);
    bytes.extend_from_slice(
        &fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/rars/rar50/multifile.rar"
        ))
        .unwrap(),
    );
    fs::write(&path, &bytes).unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(
        entry_names(&workspace),
        ["hello.txt", "tiny.txt", "random_4k.bin"]
    );
    let document = workspace.document.as_ref().unwrap();
    let rows: Vec<_> = document
        .properties
        .format_details
        .iter()
        .map(|detail| format!("{}: {}", detail.label, detail.value))
        .collect();
    assert_eq!(
        rows[..3],
        [
            "Version: RAR 5",
            "Self-extracting: Yes",
            "Archive starts at: byte 4,096"
        ]
    );
    // It can be edited: a save keeps the program in front of the archive.
    select_entry(&mut workspace, "tiny.txt");
    assert!(workspace.toolbar_state().can_delete);
}

/// RAR names a folder without the trailing slash. Its record shares the
/// folder's row instead of showing the folder a second time.
#[test]
fn a_rar_folder_record_shares_the_folder_row() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let path = fixture.directory.join("Field Notes.rar");
    let hex: String = include_str!("../../../tests/fixtures/rar-field-notes.hex")
        .split_whitespace()
        .collect();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    fs::write(&path, bytes).unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let document = workspace.document.clone().unwrap();
    let expanded = ["Field Notes/", "Field Notes/Data/", "Field Notes/Journal/"]
        .map(str::to_owned)
        .into_iter()
        .collect();
    let rows = document
        .view_rows(
            "",
            None,
            ViewMode::Outline,
            &expanded,
            &CancellationToken::new(),
        )
        .unwrap();
    let paths: Vec<_> = rows
        .iter()
        .map(|row| row_full_path(&document, *row))
        .collect();
    assert_eq!(
        paths,
        [
            "Field Notes/",
            "Field Notes/Data/",
            "Field Notes/Data/readings.csv",
            "Field Notes/Journal/",
            "Field Notes/Journal/2026-11-28.txt",
            "Field Notes/Journal/2026-11-29.txt",
            "Field Notes/README.txt",
        ]
    );
    let records: Vec<_> = rows
        .iter()
        .filter(|row| row.folder.is_some())
        .map(|row| {
            row.entry
                .map(|index| document.row_entry(index).name.display.as_str())
        })
        .collect();
    assert_eq!(
        records,
        [
            Some("Field Notes"),
            Some("Field Notes/Data"),
            Some("Field Notes/Journal")
        ]
    );
}

fn wait_for_save_review(workspace: &mut ArchiveWorkspace) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while workspace.current.is_some() && workspace.save_review.is_none() {
        workspace.poll();
        assert!(
            std::time::Instant::now() < deadline,
            "no save review arrived"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(workspace.save_review.is_some(), "{:?}", workspace.error);
}

#[test]
fn canceling_the_native_save_as_review_keeps_the_file_that_appeared_after_the_choice() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();
    let chosen = fixture.directory.join("chosen.zip");
    workspace.dispatch_command(WorkspaceCommand::SaveAs, &context);
    let purpose = workspace
        .native_picker_request
        .take()
        .expect("Save As picker");
    workspace.native_picker = Some(PendingNativePicker {
        generation: workspace.generation,
        purpose,
        future: Box::pin(std::future::ready(Ok(Some(crate::Picked::paths(vec![
            chosen.clone(),
        ]))))),
        waker: Waker::from(Arc::new(PickerRepaint(context.clone()))),
    });
    fs::write(&chosen, b"another application's file").unwrap();
    workspace.poll_native_picker(&context);
    wait_for_save_review(&mut workspace);
    workspace.set_native_alerts(Box::new(|alert, _| {
        assert_eq!(alert.question, "Replace this file?");
        assert!(alert.detail.contains("chosen.zip"));
        assert_eq!(alert.default_action(), None);
        assert_eq!(alert.default_label(), "Cancel");
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    workspace.service_save_review(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert!(workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_eq!(fs::read(&chosen).unwrap(), b"another application's file");
}

#[test]
fn aborting_a_save_withdraws_its_dialog_and_a_late_approval_cannot_publish() {
    use std::sync::atomic::AtomicBool;

    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();
    let destination = fixture.directory.join("existing.zip");
    fs::write(&destination, b"previous file").unwrap();
    let observed = Arc::new(std::sync::Mutex::new(None::<Arc<AtomicBool>>));
    workspace.set_native_alerts(Box::new({
        let observed = observed.clone();
        move |alert, _| {
            let signal = alert.close_requested.expect("dismissal signal");
            *observed.lock().unwrap() = Some(signal.clone());
            Box::pin(std::future::poll_fn(move |_| {
                if signal.load(Ordering::Acquire) {
                    // Simulate a click that arrived during native dismissal.
                    Poll::Ready(NativeAlertAnswer::Action(0))
                } else {
                    Poll::Pending
                }
            }))
        }
    }));
    workspace.start_save_as(destination.clone(), &context);
    wait_for_save_review(&mut workspace);
    workspace.service_save_review(&NoNativeParent, &context);
    let old = observed.lock().unwrap().clone().unwrap();
    assert!(!old.load(Ordering::Acquire));

    workspace.cancel();
    finish_job(&mut workspace);
    assert!(old.load(Ordering::Acquire));
    workspace.service_save_review(&NoNativeParent, &context);
    assert!(workspace.save_review.is_none());
    assert!(workspace.has_staged_edits());
    assert_eq!(fs::read(&destination).unwrap(), b"previous file");
    assert_eq!(fs::read(&fixture.path).unwrap(), original);

    workspace.set_native_alerts(Box::new(move |alert, _| {
        let now = alert.close_requested.expect("new dismissal signal");
        assert!(!Arc::ptr_eq(&old, &now));
        assert!(!now.load(Ordering::Acquire));
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    workspace.start_save_as(destination.clone(), &context);
    wait_for_save_review(&mut workspace);
    workspace.service_save_review(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!workspace.has_staged_edits());
    assert_ne!(fs::read(&destination).unwrap(), b"previous file");
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn canceling_native_metadata_review_during_close_keeps_the_archive_and_edits() {
    let fixture = Fixture::new(b"unused.txt");
    // The replacement writes a new modification time but has no access
    // time to replace the old one with.
    let original = stored_zip_records_with_access(
        &[(b"notes.txt", b"old", 0)],
        Some((1000, 0o100644)),
        Some(2000),
    );
    fs::write(&fixture.path, &original).unwrap();
    let input = fixture.directory.join("notes.txt");
    fs::write(&input, b"replacement").unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.add_dropped_inputs(vec![input], &context);
    finish_job(&mut workspace);
    workspace.answer_add_alert(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert!(workspace.has_staged_edits());

    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    workspace.answer_transition(Decision::Save, &context);
    wait_for_save_review(&mut workspace);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    workspace.set_native_input_review(Box::new(|alert, _| {
        assert_eq!(alert.question, "Save these archive changes?");
        assert_eq!(alert.destructive, Some(0));
        assert_eq!(alert.default_action(), None);
        let details = alert.details.unwrap();
        assert!(details.contains("notes.txt"));
        assert!(details.contains("Local header drops fields 0x5455"));
        assert!(details.contains("Central header drops fields 0x5455"));
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    workspace.service_save_review(&NoNativeParent, &context);
    finish_job(&mut workspace);
    workspace.resume_transition(&context);
    assert!(workspace.transition.is_none());
    assert!(workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

/// A TAR in two gzip members, which a save writes as one: the review lists
/// the change before anything is published.
#[test]
fn a_compressed_tar_save_lists_what_its_stream_loses_before_saving() {
    use arcforge_core::archive::stream::{StreamFormat, StreamWriteOptions, create_stream};
    use arcforge_core::archive::tar::{TarVariant, TarWriteOptions};
    use arcforge_core::archive::{
        CreateFormat, CreateOptions, InputLimits, StreamLimits, create_archive,
        plan_new_archive_inputs,
    };

    let fixture = Fixture::new(b"unused.txt");
    let cancel = CancellationToken::new();
    let plan = |paths: &[PathBuf]| {
        plan_new_archive_inputs(paths, &InputLimits::default(), &cancel).unwrap()
    };
    let keep = fixture.directory.join("keep.txt");
    let drop = fixture.directory.join("drop.txt");
    fs::write(&keep, b"keep").unwrap();
    fs::write(&drop, b"drop").unwrap();
    let tar = fixture.directory.join("notes.tar");
    create_archive(
        &plan(&[keep, drop]),
        &tar,
        &CreateOptions {
            format: CreateFormat::Tar(TarWriteOptions {
                variant: TarVariant::Pax,
                compression: None,
            }),
            ..CreateOptions::default()
        },
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let bytes = fs::read(&tar).unwrap();
    let mut source = Vec::new();
    for (index, part) in [&bytes[..1024], &bytes[1024..]].into_iter().enumerate() {
        let input = fixture.directory.join(format!("part{index}"));
        fs::write(&input, part).unwrap();
        let output = fixture.directory.join(format!("part{index}.gz"));
        create_stream(
            &plan(&[input]),
            &output,
            &StreamWriteOptions {
                format: StreamFormat::Gzip,
                level: 6,
            },
            false,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        source.extend(fs::read(&output).unwrap());
    }
    let path = fixture.directory.join("notes.tar.gz");
    fs::write(&path, &source).unwrap();

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path.clone(), &context);
    finish_job(&mut workspace);
    let drop = workspace
        .document
        .as_ref()
        .unwrap()
        .snapshot
        .entries
        .iter()
        .position(|entry| entry.name.display == "drop.txt");
    let row = workspace
        .rows
        .iter()
        .position(|row| row.entry == drop)
        .unwrap();
    workspace.select_row(row, egui::Modifiers::NONE);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    wait_for_save_review(&mut workspace);
    workspace.set_native_input_review(Box::new(|alert, _| {
        assert_eq!(alert.question, "Save these archive changes?");
        let details = alert.details.unwrap();
        assert!(
            details.contains(
                "Compressed stream · The 2 gzip members become one, and the headers after the first are not kept."
            ),
            "{details}"
        );
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    workspace.service_save_review(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert!(workspace.has_staged_edits());
    assert_eq!(fs::read(&path).unwrap(), source);
}

#[test]
fn a_source_changed_by_another_application_is_kept_and_edits_stay_staged() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let other = stored_zip_entries(&[(b"other-application.txt", b"newer bytes")]);
    fs::write(&fixture.path, &other).unwrap();

    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    assert!(workspace.source_changed);
    assert_eq!(fs::read(&fixture.path).unwrap(), other);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(
        document.edits.removed.len(),
        1,
        "staged edits are not discarded"
    );
    let state = workspace.toolbar_state();
    assert!(state.dirty && !state.can_save && !state.can_save_as);

    // Reopen first checks whether the contents changed. They did, so it asks
    // before discarding the staged deletion, then reads the new file.
    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.document.as_ref().unwrap().edits.removed.len(), 1);
    assert_eq!(
        asked(&workspace),
        Some((
            Transition::Revert,
            Prompt::Revert {
                source_changed: true
            }
        ))
    );
    workspace.answer_transition(Decision::Proceed, &context);
    finish_job(&mut workspace);
    assert!(!workspace.source_changed);
    assert!(
        workspace.status.contains("changed on disk"),
        "{}",
        workspace.status
    );
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(
        document.snapshot.entries[0].name.display,
        "other-application.txt"
    );
    let staged: Vec<_> = fs::read_dir(&fixture.directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(staged, [std::ffi::OsString::from("fixture.zip")]);
}

/// Write the same bytes again, as a program that saves an unchanged document
/// does. A new date alone is no change where the volume counts writes.
fn rewrite_unchanged(path: &std::path::Path) {
    let bytes = fs::read(path).unwrap();
    let mut file = fs::File::options().write(true).open(path).unwrap();
    std::io::Write::write_all(&mut file, &bytes).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(120);
    file.set_modified(later).unwrap();
}

#[test]
fn save_after_the_same_bytes_were_written_still_replaces_the_archive() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    rewrite_unchanged(&fixture.path);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(workspace.status.contains("after rechecking it on disk"));
    assert!(!workspace.source_changed);
    assert!(!workspace.toolbar_state().dirty);
    assert_eq!(fixture.document().snapshot.entries.len(), 1);
}

#[test]
fn reopen_keeps_staged_edits_when_the_same_bytes_were_written() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let before = workspace.document.as_ref().unwrap().source.id.clone();
    rewrite_unchanged(&fixture.path);
    // A read that noticed the new date marks the document as changed.
    workspace.source_changed = true;
    assert!(!workspace.toolbar_state().can_save);

    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    finish_job(&mut workspace);
    assert!(
        workspace.transition.is_none(),
        "no discard prompt is needed"
    );
    assert!(!workspace.source_changed);
    let document = workspace.document.as_ref().unwrap();
    assert_ne!(document.source.id, before, "bound to the current file");
    assert_eq!(document.edits.removed.len(), 1);
    assert!(workspace.toolbar_state().can_save);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(fixture.document().snapshot.entries.len(), 1);
}

#[test]
fn a_cancelled_revalidation_cannot_clear_the_conflict_later() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    rewrite_unchanged(&fixture.path);
    workspace.source_changed = true;
    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    assert!(workspace.revalidating.is_some());
    workspace.cancel();
    finish_job(&mut workspace);
    assert!(workspace.revalidating.is_none());

    // A later edit reply must not count as the revalidation.
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(workspace.source_changed);
    assert!(!workspace.toolbar_state().can_save);
    assert!(!workspace.status.contains("same entries"));
}

#[test]
fn reopen_without_a_conflict_still_asks_before_discarding_staged_edits() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    assert_eq!(
        asked(&workspace),
        Some((
            Transition::Revert,
            Prompt::Revert {
                source_changed: false
            }
        ))
    );
}

#[test]
fn the_portable_title_names_the_archive_and_marks_staged_edits() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    assert_eq!(
        ArchiveWorkspace::default().portable_window_title(),
        "ArcForge"
    );
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let separator = if cfg!(windows) { " - " } else { " — " };
    assert_eq!(
        workspace.portable_window_title(),
        format!("*fixture.zip{separator}ArcForge")
    );
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.portable_window_title(),
        format!("fixture.zip{separator}ArcForge")
    );
}

#[test]
fn save_from_the_close_alert_saves_once_then_closes() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    workspace.answer_transition(Decision::Save, &context);
    assert!(workspace.saving.is_some(), "the save starts first");
    assert!(workspace.document.is_some());
    // Repeated close events while saving neither ask again nor cancel it.
    assert!(workspace.hold_window_close());
    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    assert!(workspace.saving.is_some());
    finish_job(&mut workspace);
    workspace.resume_transition(&context);
    assert!(workspace.document.is_none(), "{}", workspace.status);
    assert!(workspace.transition.is_none());
    assert_eq!(fixture.document().snapshot.entries.len(), 1);
    // Nothing runs again on later frames.
    workspace.resume_transition(&context);
    assert!(workspace.current.is_none());
}

#[test]
fn a_failed_save_from_the_alert_keeps_the_document_and_drops_the_transition() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let other = stored_zip_entries(&[(b"other-application.txt", b"newer bytes")]);
    fs::write(&fixture.path, &other).unwrap();
    let replacement = fixture.directory.join("another.zip");
    workspace.open(replacement, &context);
    workspace.answer_transition(Decision::Save, &context);
    finish_job(&mut workspace);
    workspace.resume_transition(&context);
    assert!(workspace.transition.is_none());
    assert!(workspace.source_changed);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(
        document.snapshot.path(),
        fixture.path,
        "the other archive was not opened"
    );
    assert_eq!(document.edits.removed.len(), 1);
    assert!(
        workspace
            .status
            .ends_with("ArcForge did not open the other archive."),
        "{}",
        workspace.status
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), other);
}

#[test]
fn cancel_keeps_the_document_and_dont_save_runs_the_transition() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();
    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    workspace.answer_transition(Decision::Cancel, &context);
    assert!(workspace.transition.is_none());
    assert!(workspace.toolbar_state().dirty);

    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    workspace.answer_transition(Decision::Proceed, &context);
    assert!(workspace.document.is_none());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn close_window_with_save_closes_the_viewport_after_the_save() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    assert!(workspace.hold_window_close());
    workspace.answer_transition(Decision::Save, &context);
    finish_job(&mut workspace);
    workspace.resume_transition(&context);
    assert!(workspace.document.is_none());
    // The next close request is not held.
    assert!(!workspace.hold_window_close());
    assert_eq!(fixture.document().snapshot.entries.len(), 1);
}

#[test]
fn revert_keeps_the_document_until_the_reload_succeeds() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    assert!(workspace.toolbar_state().can_reopen);
    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    workspace.answer_transition(Decision::Proceed, &context);
    // While the reload runs, the edits and their undo step are still there.
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.edits.removed.len(), 1);
    assert!(document.edits.can_undo());
    // A view change or search must not replace (and so cancel) the reload.
    assert!(!workspace.workspace_idle());
    let ticket = workspace.current;
    workspace.query = "unused".into();
    workspace.filter(&context);
    assert_eq!(workspace.current, ticket);
    workspace.query.clear();
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().unwrap();
    assert!(!document.edits.is_dirty());
    assert!(!document.edits.can_undo() && !document.edits.can_redo());
    assert_eq!(document.snapshot.entries.len(), 2);
    assert!(
        workspace
            .status
            .starts_with("Reverted to the saved version"),
        "{}",
        workspace.status
    );
    assert!(
        !workspace.toolbar_state().can_reopen,
        "nothing left to revert"
    );
}

fn opened_workspace(fixture: &Fixture, context: &egui::Context) -> ArchiveWorkspace {
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), context);
    finish_job(&mut workspace);
    workspace
}

#[cfg(target_os = "macos")]
#[test]
fn mac_comment_counter_tracks_utf8_bytes_and_unknown_comments_stay_read_only() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let size = egui::vec2(1092.0, 666.0);
    let mut workspace = opened_workspace(&fixture, &context);
    let bytes = fs::read(&fixture.path).unwrap();
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let mut frame = 1;
    for (value, label) in [
        ("Å".to_owned(), "2 of 65,535 bytes"),
        ("a".repeat(65_533) + "Å", "65,535 of 65,535 bytes"),
        ("a".repeat(65_534) + "Å", "65,536 of 65,535 bytes"),
    ] {
        workspace.comment_draft = Some(super::comment::CommentDraft::new(
            workspace.generation,
            value,
        ));
        native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
        let output = native_workspace_frame(&context, &mut workspace, size, frame + 1, vec![]);
        let (counter, clip) = painted_text_rect(&output, label).expect(label);
        assert!(clip.contains_rect(counter), "{label}");
        let (cancel, clip) = painted_text_rect(&output, "Cancel").expect("visible Cancel");
        assert!(clip.contains_rect(cancel) && cancel.top() >= counter.bottom());
        assert!(workspace.has_unsaved_changes() && !workspace.has_staged_edits());
        frame += 2;
    }
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
    let mut legacy = bytes;
    assert!(legacy.ends_with(&[0, 0]));
    let end = legacy.len() - 2;
    legacy[end..].copy_from_slice(&1_u16.to_le_bytes());
    legacy.push(0xff);
    fs::write(&fixture.path, &legacy).unwrap();
    let mut other = opened_workspace(&fixture, &context);
    let document = other.document.as_deref().unwrap();
    assert!(super::comment::effective_comment(document).is_none());
    let output = native_workspace_frame(&context, &mut other, size, frame + 2, vec![]);
    assert!(
        painted_text_rect(
            &output,
            "The comment's encoding is unknown, so it cannot be edited here."
        )
        .is_some()
    );
    assert!(!other.has_unsaved_changes());
    assert_eq!(fs::read(&fixture.path).unwrap(), legacy);
}

#[test]
fn an_archive_comment_is_one_undo_step_and_is_written_by_save() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    assert!(workspace.toolbar_state().can_edit_comment);
    workspace.edit(EditAction::Comment("Prüfung\nline 2".into()), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.edits.archive_comment(), Some("Prüfung\nline 2"));
    assert!(workspace.has_staged_edits());
    assert!(workspace.portable_window_title().starts_with('*'));

    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits());
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    finish_job(&mut workspace);
    assert!(workspace.has_staged_edits());

    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().unwrap();
    assert!(!document.edits.is_dirty());
    assert_eq!(
        document.properties.comment.text.as_deref(),
        Some("Prüfung\nline 2")
    );
    assert!(
        workspace.status.ends_with(" · archive comment changed"),
        "{}",
        workspace.status
    );
}

#[test]
fn the_original_comment_text_is_not_a_staged_change() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.edit(EditAction::Comment("new".into()), &context);
    finish_job(&mut workspace);
    // Typing the original (empty) comment back clears the change as a new
    // undo step instead of staging an identical comment.
    workspace.edit(EditAction::Comment(String::new()), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().unwrap();
    assert!(!document.edits.is_dirty());
    assert!(document.edits.can_undo());
}

#[test]
fn a_refused_comment_stages_nothing_and_reports_why() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.edit(EditAction::Comment("end PK\u{5}\u{6}".into()), &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits());
    let error = workspace.error.as_deref().unwrap_or_default();
    assert!(error.contains("end-record signature"), "{error}");
}

#[test]
fn save_writes_a_comment_that_was_typed_but_not_staged() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.comment_draft = Some(super::comment::CommentDraft::new(
        workspace.generation,
        "typed, not staged".into(),
    ));
    // The draft counts as an unsaved change for Save and the title.
    assert!(!workspace.has_staged_edits());
    assert!(workspace.toolbar_state().can_save);
    assert!(workspace.portable_window_title().starts_with('*'));
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(workspace.comment_draft.is_none());
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(
        document.properties.comment.text.as_deref(),
        Some("typed, not staged")
    );
    assert!(!workspace.has_unsaved_changes());
}

#[test]
fn a_refused_draft_is_kept_after_the_save_fails() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let original = std::fs::read(&fixture.path).unwrap();
    workspace.comment_draft = Some(super::comment::CommentDraft::new(
        workspace.generation,
        "end PK\u{5}\u{6}".into(),
    ));
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    let error = workspace.error.as_deref().unwrap_or_default();
    assert!(error.contains("end-record signature"), "{error}");
    assert_eq!(
        workspace.pending_comment_draft().as_deref(),
        Some("end PK\u{5}\u{6}")
    );
    assert!(workspace.has_staged_edits());
    assert_eq!(std::fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn closing_with_only_a_typed_comment_asks_first() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.comment_draft = Some(super::comment::CommentDraft::new(
        workspace.generation,
        "typed".into(),
    ));
    assert!(workspace.hold_window_close());
    assert!(
        workspace
            .transition
            .as_ref()
            .is_some_and(|pending| pending.prompt().is_some())
    );
}

#[test]
fn closing_the_window_during_a_revert_does_not_ask_again() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    workspace.answer_transition(Decision::Proceed, &context);
    // Revert already confirmed discarding the edits.
    assert!(!workspace.hold_window_close());
    assert!(workspace.transition.is_none());
}

#[test]
fn an_alert_that_cannot_be_shown_keeps_the_document_and_says_why() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    workspace.close(&context);
    workspace.answer_transition(Decision::Unavailable, &context);
    assert!(workspace.transition.is_none());
    assert_eq!(workspace.document.as_ref().unwrap().edits.removed.len(), 1);
    let error = workspace.error.as_deref().unwrap();
    assert!(
        error.starts_with("ArcForge could not ask whether to save your changes"),
        "{error}"
    );
    assert!(
        error.ends_with(
            "so it kept the archive open. Save the archive, or repeat the action to discard the changes."
        ),
        "{error}"
    );
    // Repeating the action without further edits discards them.
    workspace.close(&context);
    workspace.resume_transition(&context);
    assert!(workspace.document.is_none());
}

#[test]
fn a_new_edit_after_an_unavailable_alert_asks_again() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    workspace.close(&context);
    workspace.answer_transition(Decision::Unavailable, &context);
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    finish_job(&mut workspace);
    // The edits changed since the message, so closing asks again.
    workspace.close(&context);
    assert!(
        workspace
            .transition
            .as_ref()
            .is_some_and(|pending| pending.prompt().is_some())
    );
    assert!(workspace.document.is_some());
}

#[test]
fn a_cancelled_save_panel_ends_the_transition_before_the_next_save() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    // Save from the close alert opened the Save panel.
    workspace.transition = Some(PendingTransition::saving_for_test(Transition::CloseArchive));
    let (mut picker, result) = controlled_picker(workspace.generation, &context);
    picker.purpose = NativePickerPurpose::SaveAs;
    workspace.native_picker = Some(picker);
    result.send(None).expect("cancel the Save panel");
    workspace.poll_native_picker(&context);
    workspace.settle_transition_save();
    assert!(workspace.transition.is_none());
    assert_eq!(
        workspace.status,
        "The changes were not saved. ArcForge kept the archive open."
    );
    // A later Save from the menu saves and keeps the archive open.
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some());
    assert!(!workspace.has_staged_edits());
}

#[test]
fn a_save_with_warnings_stops_the_transition_so_they_can_be_read() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    workspace.transition = Some(PendingTransition::saving_for_test(Transition::CloseWindow));
    workspace.status = "Saved fixture.zip".into();
    workspace.error = Some("flushing its folder entry failed".into());
    workspace.transition_saved();
    assert!(workspace.transition.is_none());
    assert_eq!(
        workspace.status,
        "Saved fixture.zip ArcForge kept the window open so you can read the warning."
    );
}

#[test]
fn a_failed_revert_keeps_the_edits_and_undo_history() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();
    fs::remove_file(&fixture.path).unwrap();
    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    workspace.answer_transition(Decision::Proceed, &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.edits.removed.len(), 1);
    assert!(document.edits.can_undo());
    assert!(workspace.error.is_some());
    assert!(
        workspace.status.contains("not reverted"),
        "{}",
        workspace.status
    );
    fs::write(&fixture.path, original).unwrap();
}

#[test]
fn a_clean_document_closes_without_asking() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(!workspace.toolbar_state().dirty);
    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    assert!(workspace.transition.is_none());
    assert!(workspace.document.is_none());
}

#[test]
fn extraction_from_an_edited_folder_does_not_restore_removed_descendants() {
    let fixture = Fixture::new(b"replaced.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"folder/", b""),
            (b"folder/drop.txt", b"remove"),
            (b"folder/keep.txt", b"keep"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.set_view(ViewMode::List, &context);
    finish_job(&mut workspace);
    workspace.select_row(1, egui::Modifiers::NONE);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.document.as_ref().unwrap().edits.removed,
        BTreeSet::from([1])
    );
    workspace.select_row(0, egui::Modifiers::NONE);
    workspace.review_extraction_parent(ExtractionScope::Selected, fixture.directory.clone(), false);
    workspace.extraction.placement = Placement::NewDirectory;
    let destination = workspace.extraction.destination.clone();
    start_default_extraction(&mut workspace, &context);
    finish_job(&mut workspace);
    let ExtractionState::Finished(Ok(report)) = &workspace.extraction.state else {
        panic!("staged extraction did not complete");
    };
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(
        fs::read(destination.join("folder/keep.txt")).unwrap(),
        b"keep"
    );
    assert!(!destination.join("folder/drop.txt").exists());
    assert!(workspace.toolbar_state().dirty);
}

#[test]
fn inline_folder_rename_preserves_selection_through_undo_redo_extraction_and_save() {
    let fixture = Fixture::new(b"initial.txt");
    let original = stored_zip_entries(&[(b"folder/", b""), (b"folder/guide.txt", b"chapter")]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    assert_eq!(
        workspace.selected_folders,
        BTreeSet::from(["folder/".into()])
    );
    workspace.dispatch_command(WorkspaceCommand::RenameSelected, &context);
    let size = egui::vec2(1300.0, 780.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    assert!(context.memory(|memory| memory.has_focus(rename::editor_id())));
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        1,
        vec![egui::Event::Text("manual".into())],
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        2,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    finish_job(&mut workspace);
    assert_eq!(
        workspace.selected_folders,
        BTreeSet::from(["manual/".into()])
    );
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .entry(1)
            .unwrap()
            .name
            .display,
        "manual/guide.txt"
    );
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.selected_folders,
        BTreeSet::from(["folder/".into()])
    );
    assert!(!workspace.toolbar_state().dirty);
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.selected_folders,
        BTreeSet::from(["manual/".into()])
    );
    assert!(workspace.toolbar_state().dirty);
    workspace.review_extraction_parent(ExtractionScope::Selected, fixture.directory.clone(), false);
    workspace.extraction.placement = Placement::NewDirectory;
    let destination = workspace.extraction.destination.clone();
    start_default_extraction(&mut workspace, &context);
    finish_job(&mut workspace);
    assert_eq!(
        fs::read(destination.join("manual/guide.txt")).unwrap(),
        b"chapter"
    );
    let saved = fixture.directory.join("renamed.zip");
    workspace.start_save_as(saved.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.path(), saved);
    assert_eq!(document.entry(0).unwrap().name.display, "manual/");
    assert_eq!(document.entry(1).unwrap().name.display, "manual/guide.txt");
    assert!(!workspace.toolbar_state().dirty);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

struct Fixture {
    directory: PathBuf,
    path: PathBuf,
}

/// Every platform reads the selected state of a row in a named list, and
/// can open and close a folder from its row (#688).
#[test]
fn archive_outline_reports_selection_and_handles_accessible_disclosure() {
    use egui::accesskit::{Action, ActionRequest, Role, TreeId, TreeUpdate};

    let (table_role, row_role) = super::archive_list_roles(true);

    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Documents/Guide.txt", b"guide"),
            (b"README.txt", b"readme"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::Outline, &context);
    finish_job(&mut workspace);
    let mut frame_index = 0;
    let width = std::cell::Cell::new(1100.0);
    let mut tree = |workspace: &mut ArchiveWorkspace, request: Option<ActionRequest>| {
        frame_index += 1;
        native_workspace_frame(
            &context,
            workspace,
            egui::vec2(width.get(), 680.0),
            frame_index,
            request
                .into_iter()
                .map(egui::Event::AccessKitActionRequest)
                .collect(),
        )
        .platform_output
        .accesskit_update
        .expect("enabled accessibility tree")
    };
    let find_row = |update: TreeUpdate, label| {
        update
            .nodes
            .into_iter()
            .find(|(_, node)| node.role() == row_role && node.label() == Some(label))
            .expect("visible archive row")
    };
    let vertical_navigation_gap = |update: &TreeUpdate| {
        let center_y = |role, text| {
            let bounds = update
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() == role && node.label().or(node.value()) == Some(text)
                })
                .and_then(|(_, node)| node.bounds())
                .expect("visible navigation control");
            (bounds.y0 + bounds.y1) / 2.0
        };
        center_y(Role::Label, "Outline") - center_y(Role::Button, "fixture.zip")
    };
    let request = |target_node, action| ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node,
        data: None,
    };

    let (readme, node) = find_row(tree(&mut workspace, None), "README.txt");
    assert_eq!(
        node.is_selected(),
        Some(false),
        "an unselected file remains selectable"
    );
    assert_eq!(node.toggled(), None);
    tree(&mut workspace, Some(request(readme, Action::Click)));
    let wide = tree(&mut workspace, None);
    assert!(vertical_navigation_gap(&wide).abs() < 5.0);
    let (selected_readme, node) = find_row(wide, "README.txt");
    assert_eq!(selected_readme, readme);
    assert_eq!(node.is_selected(), Some(true));
    assert_eq!(node.toggled(), None);

    width.set(220.0);
    let compact = tree(&mut workspace, None);
    assert!(
        vertical_navigation_gap(&compact) > 20.0,
        "the view caption wraps below the breadcrumb"
    );
    let (compact_readme, node) = find_row(compact, "README.txt");
    assert_eq!(
        compact_readme, readme,
        "wrapping the breadcrumb keeps the row ID"
    );
    assert_eq!(node.is_selected(), Some(true));
    width.set(1100.0);

    let (documents, node) = find_row(tree(&mut workspace, None), "Documents");
    assert_eq!(node.is_expanded(), Some(false));
    assert!(node.supports_action(Action::Expand));
    tree(&mut workspace, Some(request(documents, Action::Expand)));
    finish_job(&mut workspace);
    let expanded = tree(&mut workspace, None);
    let (_, table) = expanded
        .nodes
        .iter()
        .find(|(_, node)| node.role() == table_role && node.label() == Some("Archive contents"))
        .expect("a named archive list");
    assert_eq!(
        hit_test::parent_for_readers(&expanded, "Documents").as_deref(),
        Some("Archive contents")
    );
    assert_eq!(
        table.size_of_set(),
        Some(3),
        "readers count the visible rows, not the column headers (#698)"
    );
    let position = |label| {
        expanded
            .nodes
            .iter()
            .find(|(_, node)| node.role() == row_role && node.label() == Some(label))
            .and_then(|(_, node)| node.position_in_set())
    };
    assert_eq!(
        [
            position("Documents"),
            position("Guide.txt"),
            position("README.txt")
        ],
        [Some(0), Some(1), Some(2)]
    );
    let (_, guide) = expanded
        .nodes
        .iter()
        .find(|(_, node)| node.role() == row_role && node.label() == Some("Guide.txt"))
        .expect("the expanded folder reveals its file");
    assert_eq!(guide.level(), Some(1));
    let (expanded_documents, node) = find_row(expanded, "Documents");
    assert_eq!(expanded_documents, documents);
    assert_eq!(node.is_expanded(), Some(true));
    assert!(node.supports_action(Action::Collapse));
    tree(&mut workspace, Some(request(documents, Action::Collapse)));
    finish_job(&mut workspace);
    let collapsed = tree(&mut workspace, None);
    assert!(
        !collapsed
            .nodes
            .iter()
            .any(|(_, node)| node.role() == row_role && node.label() == Some("Guide.txt"))
    );
    assert_eq!(
        find_row(collapsed, "Documents").1.is_expanded(),
        Some(false)
    );

    workspace.query = "guide".into();
    workspace.filter(&context);
    finish_job(&mut workspace);
    let (_, node) = find_row(tree(&mut workspace, None), "Documents");
    assert_eq!(
        node.is_expanded(),
        Some(true),
        "a search holds its folders open"
    );
    assert!(!node.supports_action(Action::Collapse));
}

#[test]
fn archive_path_follows_the_selected_file_and_opens_its_parent_folder() {
    let fixture = Fixture::new(b"Documents/Notes/Guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::List, &context);
    finish_job(&mut workspace);
    workspace.native_archive_path_bounds = Some(egui::Rect::ZERO);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    let (_, folders, file) = workspace.native_archive_path().unwrap();
    use ArchivePathLevel::{Archive, Folder};
    assert_eq!(
        folders,
        [
            Archive("fixture.zip".into()),
            Folder("Documents".into()),
            Folder("Notes".into())
        ]
    );
    assert_eq!(file.as_deref(), Some("Guide.txt"));

    workspace.open_archive_path_level(3, &context);
    #[cfg(target_os = "macos")]
    assert!(!workspace.take_render_view_request());
    assert!(
        workspace.folder.is_none(),
        "a file is not a folder destination"
    );
    workspace.open_archive_path_level(2, &context);
    #[cfg(target_os = "macos")]
    assert!(workspace.take_render_view_request());
    assert_eq!(workspace.folder.as_deref(), Some("Documents/Notes/"));
    finish_job(&mut workspace);
    workspace.open_archive_path_level(0, &context);
    #[cfg(target_os = "macos")]
    assert!(workspace.take_render_view_request());
    assert!(workspace.folder.is_none());
}

#[test]
fn opening_an_archive_path_ancestor_clears_a_selection_hidden_in_that_folder() {
    let fixture = Fixture::new(b"Documents/Notes/Guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.navigate(Some("Documents/Notes/".into()), &context);
    finish_job(&mut workspace);
    workspace.native_archive_path_bounds = Some(egui::Rect::ZERO);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);

    workspace.open_archive_path_level(1, &context);
    finish_job(&mut workspace);

    assert!(matches!(workspace.rows.as_slice(), [row] if row.folder.is_some()));
    assert_eq!(workspace.selection_count(), 0);
    let (_, folders, file) = workspace.native_archive_path().unwrap();
    use ArchivePathLevel::{Archive, Folder};
    assert_eq!(
        folders,
        [Archive("fixture.zip".into()), Folder("Documents".into())]
    );
    assert_eq!(file, None);
}

#[test]
fn archive_path_keeps_the_sole_selection_after_additive_deselect() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Documents/Notes/Guide.txt", b"guide"),
            (b"Other.txt", b"other"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::List, &context);
    finish_job(&mut workspace);

    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::COMMAND, &context);
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::COMMAND, &context);

    assert_eq!(workspace.selected_entries, BTreeSet::from([0]));
    assert_eq!(
        workspace.archive_path_focus(),
        (Some("Documents/Notes"), Some("Guide.txt"))
    );
}

#[test]
fn archive_column_sort_reverses_numeric_siblings_without_detaching_children() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"A/big.txt", &[0; 100]),
            (b"A/small.txt", &[0; 9]),
            (b"B/other.txt", &[0; 20]),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.expanded_folders = BTreeSet::from(["A/".into(), "B/".into()]);
    workspace.filter(&context);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let paths = |workspace: &ArchiveWorkspace| {
        let document = workspace.document.as_ref().unwrap();
        workspace
            .rows
            .iter()
            .map(|&row| row_full_path(document, row))
            .collect::<Vec<_>>()
    };
    workspace.sort_archive_rows(Column::Size, &context);
    finish_job(&mut workspace);
    assert_eq!(
        paths(&workspace),
        ["B/", "B/other.txt", "A/", "A/small.txt", "A/big.txt"]
    );
    assert_eq!(workspace.selected, Some(0));
    workspace.sort_archive_rows(Column::Size, &context);
    finish_job(&mut workspace);
    assert_eq!(
        paths(&workspace),
        ["A/", "A/big.txt", "A/small.txt", "B/", "B/other.txt"]
    );

    workspace.set_view(ViewMode::List, &context);
    finish_job(&mut workspace);
    assert_eq!(
        paths(&workspace),
        ["A/big.txt", "B/other.txt", "A/small.txt"]
    );
}

#[test]
fn folders_first_keeps_each_outline_group_and_both_sort_directions() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"root-big.txt", &[0; 90]),
            (b"root-small.txt", &[0; 8]),
            (b"A/big.txt", &[0; 25]),
            (b"A/Sub/item.txt", &[0; 1]),
            (b"B/other.txt", &[0; 20]),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.expanded_folders = BTreeSet::from(["A/".into(), "A/Sub/".into(), "B/".into()]);
    workspace.filter(&context);
    finish_job(&mut workspace);
    workspace.sort_archive_rows(Column::Size, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::ToggleFoldersFirst, &context);
    finish_job(&mut workspace);
    let paths = |workspace: &ArchiveWorkspace| {
        let document = workspace.document.as_ref().unwrap();
        workspace
            .rows
            .iter()
            .map(|&row| row_full_path(document, row))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        paths(&workspace),
        [
            "B/",
            "B/other.txt",
            "A/",
            "A/Sub/",
            "A/Sub/item.txt",
            "A/big.txt",
            "root-small.txt",
            "root-big.txt",
        ]
    );
    workspace.sort_archive_rows(Column::Size, &context);
    finish_job(&mut workspace);
    assert_eq!(
        paths(&workspace),
        [
            "A/",
            "A/Sub/",
            "A/Sub/item.txt",
            "A/big.txt",
            "B/",
            "B/other.txt",
            "root-big.txt",
            "root-small.txt",
        ]
    );
    workspace.dispatch_command(WorkspaceCommand::ToggleFoldersFirst, &context);
    finish_job(&mut workspace);
    assert_eq!(
        paths(&workspace),
        [
            "root-big.txt",
            "A/",
            "A/big.txt",
            "A/Sub/",
            "A/Sub/item.txt",
            "B/",
            "B/other.txt",
            "root-small.txt",
        ]
    );
}

#[test]
fn compact_outline_keeps_short_names_readable_with_both_panes_open() {
    let fixture = Fixture::new(b"entry-064.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_sidebar = true;
    workspace.show_inspector = true;
    let frame = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(900.0, 572.0),
        1,
        vec![],
    );
    let (text, clip) = painted_text_rect(&frame, "entry-064.txt").expect("archive row name");
    assert!(
        text.right() <= clip.right(),
        "name {text:?} is clipped by {clip:?}"
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn an_undated_table_uses_the_spare_date_space_for_the_partition_names() {
    let fixture = Fixture::new(b"partitions");
    fs::write(
        &fixture.path,
        include_bytes!("../../../tests/fixtures/disk/gpt-4096.img"),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_sidebar = true;
    workspace.show_inspector = true;
    for (frame, width) in [(1, 1280.0), (3, 1170.0)] {
        let size = egui::vec2(width, 800.0);
        native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
        let output = native_workspace_frame(&context, &mut workspace, size, frame + 1, vec![]);
        let (heading, _) = painted_text_rect(&output, "Name").unwrap();
        let (date, _) = painted_text_rect(&output, "Modified").unwrap();
        for name in ["Partition 1 - North.img", "Partition 2 - Files.img"] {
            let (text, clip) = painted_text_rect(&output, name)
                .filter(|(rect, _)| {
                    rect.left() >= heading.left()
                        && rect.left() < date.left()
                        && rect.top() > heading.bottom()
                })
                .unwrap_or_else(|| {
                    panic!("{name} should fit before the empty date column at {width} points")
                });
            assert!(text.right() <= clip.right() && text.right() < date.left());
        }
    }
}

// These interactions require Modified next to Name, then Size, Kind and
// Ratio. Windows starts with a shorter set and supports the same layout.
fn extended_outline(workspace: &mut ArchiveWorkspace) {
    workspace.column_order = columns::ColumnOrder::from_saved(&[Column::Modified as u8]);
    workspace.column_mask = Column::DEFAULT_MASK;
}

#[test]
fn the_windows_outline_starts_with_four_columns_and_no_truncated_headings() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    if !cfg!(windows) {
        workspace.column_order = columns::ColumnOrder::windows();
        workspace.column_mask = Column::WINDOWS_MASK;
    }
    let columns = [Column::Name, Column::Size, Column::Packed, Column::Modified];
    assert_eq!(
        workspace
            .column_order
            .shown(workspace.column_mask)
            .collect::<Vec<_>>(),
        columns
    );
    workspace.show_sidebar = true;
    workspace.show_inspector = true;
    let frame = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1280.0, 840.0),
        1,
        vec![],
    );
    // Size and Modified can also occur in the Inspector, which is painted
    // before the archive list. Compare only cells on the Name heading row.
    let header = painted_text_rect(&frame, "Name").expect("Name heading").0;
    let mut right = 0.0;
    for label in ["Name", "Size", "Packed", "Modified"] {
        let (text, clip) = painted_text_rects(&frame, label)
            .into_iter()
            .find(|(text, _)| text.y_range().contains(header.center().y))
            .unwrap_or_else(|| panic!("{label} heading"));
        assert!(
            text.left() > right,
            "{label} overlaps the previous heading at {right}"
        );
        assert!(
            text.left() >= clip.left() && text.right() <= clip.right(),
            "{label} {text:?} in {clip:?}, right overflow {}",
            text.right() - clip.right()
        );
        right = text.right();
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn the_automatic_outline_can_shrink_an_empty_date_column_before_scrolling() {
    let fixture = Fixture::new(b"package");
    fs::write(
        &fixture.path,
        include_bytes!("../../../tests/fixtures/apple-archive/linked.aar"),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    extended_outline(&mut workspace);
    workspace.expanded_folders.insert("Documents/".to_owned());
    workspace.filter(&context);
    finish_job(&mut workspace);
    let doc = workspace.document.as_ref().unwrap();
    assert!(
        workspace
            .rows
            .iter()
            .any(|&row| columns::cell(doc, row, Column::Kind) == "Symbolic link")
    );
    assert!(
        workspace
            .rows
            .iter()
            .all(|&row| columns::cell(doc, row, Column::Modified) == "—")
    );

    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        let measure = |text: &str, font| {
            ui.painter()
                .layout_no_wrap(text.into(), font, egui::Color32::WHITE)
                .size()
                .x
                .ceil()
                + 2.0 * CELL_HORIZONTAL_INSET
        };
        let date = measure("8888-88-88 88:88:88", typography::regular(METRICS.body));
        let heading = measure("Modified", typography::semibold(METRICS.header));
        let baseline = (Column::Name.width() * (METRICS.body / 13.0)).round();
        let widths = |ui: &egui::Ui| {
            table_columns(
                ui,
                doc,
                &workspace.rows,
                (workspace.column_order, workspace.column_mask),
                true,
                (1, 1, false),
                None,
            )
        };
        // Measure the other three columns at their content minimums.
        ui.set_width(baseline);
        let others: f32 = widths(ui).iter().skip(2).map(|(_, width)| width).sum();
        let available = baseline + others + date - 10.0;
        ui.set_width(available);
        let result = widths(ui);
        assert!(result[0].1 >= baseline);
        assert!(result[1].1 >= heading + 13.0);
        let total: f32 = result.iter().map(|(_, width)| width).sum();
        assert!(
            total <= available + 0.1,
            "the Ratio column overflows by {} points",
            total - available
        );
    });
    output.textures_delta.clear();
}

#[cfg(not(target_os = "macos"))]
#[test]
fn automatic_outline_fits_extended_columns_with_both_panes_open() {
    let fixture = Fixture::new(b"entry-064.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    extended_outline(&mut workspace);
    workspace.show_sidebar = true;
    workspace.show_inspector = true;
    workspace.sort_archive_rows(Column::Ratio, &context);
    finish_job(&mut workspace);
    let frame = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1280.0, 840.0),
        1,
        vec![],
    );
    for label in ["entry-064.txt", "Modified", "Size", "Kind", "Ratio", "100%"] {
        let (text, clip) = painted_text_rect(&frame, label)
            .unwrap_or_else(|| panic!("the archive table must paint {label}"));
        assert!(
            text.left() >= clip.left() && text.right() <= clip.right(),
            "{label} {text:?} is clipped by {clip:?}"
        );
    }

    let narrow = egui::vec2(900.0, 840.0);
    let frame = native_workspace_frame(&context, &mut workspace, narrow, 2, vec![]);
    let (name, clip) = painted_text_rect(&frame, "entry-064.txt").expect("narrow archive row");
    assert!(name.right() <= clip.right(), "Name must stay readable");
    native_workspace_frame(
        &context,
        &mut workspace,
        narrow,
        3,
        vec![
            egui::Event::PointerMoved(name.center()),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(-1_000.0, 0.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Trackpad,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let frame = native_workspace_frame(&context, &mut workspace, narrow, 4, vec![]);
    let (ratio, clip) = painted_text_rect(&frame, "Ratio").expect("Ratio after scrolling");
    assert!(ratio.left() >= clip.left() && ratio.right() <= clip.right());
}

#[cfg(not(target_os = "macos"))]
#[test]
fn compact_metadata_keeps_a_kind_label_beyond_the_first_64_rows_readable() {
    let fixture = Fixture::new(b"sample");
    let mut names: Vec<_> = (0..64).map(|index| format!("entry-{index:03}")).collect();
    names.push("late.jpg".into());
    let entries: Vec<_> = names
        .iter()
        .map(|name| (name.as_bytes(), &b"x"[..]))
        .collect();
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    extended_outline(&mut workspace);
    workspace.show_sidebar = true;
    workspace.show_inspector = true;
    let size = egui::vec2(900.0, 620.0);
    let frame = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let (name, _) = painted_text_rect(&frame, "entry-000").expect("first archive row");
    workspace.reveal_keyboard_row = Some(64);
    native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        3,
        vec![
            egui::Event::PointerMoved(name.center()),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(-1_000.0, 0.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Trackpad,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let frame = native_workspace_frame(&context, &mut workspace, size, 4, vec![]);
    let (kind, clip) = painted_text_rect(&frame, "JPEG image").expect("late JPEG Kind");
    assert!(
        kind.left() >= clip.left() && kind.right() <= clip.right(),
        "Kind text {kind:?} is clipped by {clip:?}"
    );
}

#[test]
fn dragging_the_name_divider_sets_a_manual_width_without_sorting() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    extended_outline(&mut workspace);
    workspace.show_sidebar = false;
    workspace.show_inspector = false;
    let size = egui::vec2(1280.0, 620.0);
    let original = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let (modified, _) = painted_text_rect(&original, "Modified").expect("Modified heading");
    let divider = egui::pos2(modified.left() - CELL_HORIZONTAL_INSET, modified.center().y);
    let moved = divider - egui::vec2(85.0, 0.0);
    let released = divider - egui::vec2(110.0, 0.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        2,
        vec![egui::Event::PointerMoved(divider), button(divider, true)],
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        3,
        vec![egui::Event::PointerMoved(moved)],
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        4,
        vec![egui::Event::PointerMoved(released), button(released, false)],
    );
    let resized = native_workspace_frame(&context, &mut workspace, size, 5, vec![]);
    let (heading, _) =
        painted_text_rect(&resized, "Modified").expect("Modified heading after resize");
    assert!((heading.left() - (modified.left() - 110.0)).abs() < 2.0);
    assert!(!workspace.auto_size_columns);
    assert!(workspace.list_order.sort.is_none());
    workspace.dispatch_command(WorkspaceCommand::ToggleAutoSizeColumns, &context);
    let automatic = native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
    let (heading, _) = painted_text_rect(&automatic, "Modified").expect("automatic heading");
    assert!((heading.left() - modified.left()).abs() < 2.0);
    workspace.dispatch_command(WorkspaceCommand::ToggleAutoSizeColumns, &context);
    let manual = native_workspace_frame(&context, &mut workspace, size, 7, vec![]);
    let (heading, _) = painted_text_rect(&manual, "Modified").expect("restored manual heading");
    assert!((heading.left() - (modified.left() - 110.0)).abs() < 2.0);
}

/// #51: a heading follows the pointer and lands between two others. Name
/// stays first, Escape puts the heading back, and nothing is sorted.
#[test]
fn a_heading_can_be_dragged_to_another_place() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    extended_outline(&mut workspace);
    workspace.show_sidebar = false;
    workspace.show_inspector = false;
    let size = egui::vec2(1280.0, 620.0);
    let mut number = 0;
    let mut frame = |workspace: &mut ArchiveWorkspace, events| {
        number += 1;
        native_workspace_frame(&context, workspace, size, number, events)
    };
    let left = |output: &egui::FullOutput, title: &str| {
        painted_text_rect(output, title)
            .unwrap_or_else(|| panic!("{title} heading"))
            .0
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let original = frame(&mut workspace, vec![]);
    let order = workspace.column_order;
    let kind = left(&original, "Kind").center();
    let name = left(&original, "Name").left_center();
    let drag =
        |workspace: &mut ArchiveWorkspace,
         frame: &mut dyn FnMut(&mut ArchiveWorkspace, Vec<egui::Event>) -> egui::FullOutput,
         escape: bool| {
            frame(
                workspace,
                vec![egui::Event::PointerMoved(kind), button(kind, true)],
            );
            for step in 1..=4 {
                let pointer = kind + (name - kind) * (step as f32 / 4.0);
                frame(workspace, vec![egui::Event::PointerMoved(pointer)]);
            }
            assert!(workspace.column_move.is_some());
            if escape {
                frame(
                    workspace,
                    archive_key(egui::Key::Escape, egui::Modifiers::NONE),
                );
            }
            frame(workspace, vec![button(name, false)]);
            frame(workspace, vec![])
        };

    let kept = drag(&mut workspace, &mut frame, true);
    assert_eq!(workspace.column_order, order);
    assert_eq!(left(&kept, "Kind").left(), left(&original, "Kind").left());

    let moved = drag(&mut workspace, &mut frame, false);
    assert!(workspace.column_move.is_none());
    assert!(left(&moved, "Name").left() < left(&moved, "Kind").left());
    assert!(left(&moved, "Kind").left() < left(&moved, "Modified").left());
    assert!(workspace.list_order.sort.is_none());

    // The menu of the heading moves it by one place.
    let titles = |workspace: &ArchiveWorkspace, column| {
        workspace
            .archive_column_menu(Some(column))
            .into_iter()
            .filter_map(|entry| match entry {
                MenuEntry::Item {
                    command: MenuCommand::Workspace(WorkspaceCommand::MoveColumn { left, .. }),
                    enabled,
                    ..
                } => Some((left, enabled)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(&workspace, Column::Name), []);
    assert_eq!(
        titles(&workspace, Column::Kind),
        [(true, false), (false, true)]
    );
    workspace.dispatch_command(
        WorkspaceCommand::MoveColumn {
            column: Column::Kind,
            left: false,
        },
        &context,
    );
    let stepped = frame(&mut workspace, vec![]);
    assert!(left(&stepped, "Modified").left() < left(&stepped, "Kind").left());
    assert!(left(&stepped, "Kind").left() < left(&stepped, "Size").left());
}

#[test]
fn clicking_the_open_archive_in_files_clears_the_selection_without_reopening() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.favorites_rows = vec![FavoritesRow {
        root_id: egui::Id::NULL,
        path: fixture.path.clone(),
        label: "Opened ZIP".into(),
        depth: 0,
        kind: FavoritesRowKind::Archive,
        status: None,
    }];
    workspace.show_sidebar = true;
    workspace.show_inspector = false;
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(2), &context);
    let generation = workspace.generation;
    let size = egui::vec2(1280.0, 620.0);
    let initial = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let (label, _) = painted_text_rect(&initial, "Opened ZIP").expect("open archive in Files");
    click_workspace(
        &context,
        &mut workspace,
        size,
        label.center(),
        egui::PointerButton::Primary,
        2,
    );
    assert_eq!(workspace.selection_count(), 0);
    assert_eq!(workspace.inspector_tab, 0);
    assert!(workspace.show_inspector);
    assert!(workspace.preview.is_none());
    assert_eq!(workspace.generation, generation);
    assert!(workspace.current.is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_files_path_hint_waits_for_pointer_motion_after_a_context_menu() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    context.all_styles_mut(|style| {
        style.interaction.tooltip_delay = 0.0;
        style.interaction.show_tooltips_only_when_still = false;
    });
    workspace.set_native_context_menus(true);
    workspace.show_sidebar = true;
    workspace.favorites_rows = vec![FavoritesRow {
        root_id: egui::Id::NULL,
        path: fixture.path.clone(),
        label: "Sample Archive".into(),
        depth: 0,
        kind: FavoritesRowKind::Archive,
        status: None,
    }];
    let size = egui::vec2(1280.0, 620.0);
    let frame = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let point = painted_text_rect(&frame, "Sample Archive")
        .unwrap()
        .0
        .center();
    let path = native_path::display(&fixture.path);
    let hint = |workspace: &mut ArchiveWorkspace, start: u32, at: egui::Pos2| {
        let mut visible = false;
        for i in 0..15 {
            let frame = native_workspace_frame(
                &context,
                workspace,
                size,
                start + i,
                if i == 0 {
                    vec![egui::Event::PointerMoved(at)]
                } else {
                    vec![]
                },
            );
            visible |= painted_text_rect(&frame, &path).is_some();
        }
        visible
    };
    assert!(hint(&mut workspace, 2, point), "no hint before the menu");
    click_workspace(
        &context,
        &mut workspace,
        size,
        point,
        egui::PointerButton::Secondary,
        17,
    );
    workspace.take_context_menu().expect("native Files menu");
    assert!(!hint(&mut workspace, 20, point), "path under the menu");
    workspace.answer_context_menu(None, &context);
    assert!(
        !hint(&mut workspace, 35, point),
        "path returned without motion"
    );
    assert!(hint(&mut workspace, 50, point + egui::vec2(5.0, 0.0)));
}

#[test]
fn files_secondary_click_opens_a_menu_for_the_clicked_row_without_clearing_archive_selection() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    workspace.show_sidebar = true;
    workspace.show_inspector = false;
    workspace.favorites_rows = vec![
        FavoritesRow {
            root_id: egui::Id::NULL,
            path: fixture.path.parent().unwrap().to_owned(),
            label: "Sample Folder".into(),
            depth: 0,
            kind: FavoritesRowKind::Directory {
                expanded: true,
                count: Some(1),
            },
            status: None,
        },
        FavoritesRow {
            root_id: egui::Id::NULL,
            path: fixture.path.clone(),
            label: "Sample Archive".into(),
            depth: 1,
            kind: FavoritesRowKind::Archive,
            status: None,
        },
    ];
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let generation = workspace.generation;
    let size = egui::vec2(1280.0, 620.0);
    for (time, label, action) in [
        (2, "Sample Folder", "Collapse Folder"),
        (7, "Sample Archive", "Show Archive Info"),
    ] {
        let frame = native_workspace_frame(&context, &mut workspace, size, time - 1, vec![]);
        let (row, _) = painted_text_rect(&frame, label).expect("Files row");
        click_workspace(
            &context,
            &mut workspace,
            size,
            row.center(),
            egui::PointerButton::Secondary,
            time,
        );
        let menu = workspace
            .take_context_menu()
            .expect("native context menu for Files row");
        let item = menu
            .entries
            .iter()
            .position(
                |entry| matches!(entry, MenuEntry::Item { title, .. } if *title == crate::new_archive::platform_case(action)),
            )
            .expect("action for the clicked row");
        assert_eq!(workspace.selection_count(), 1);
        if label == "Sample Archive" {
            workspace.answer_context_menu(Some(item), &context);
            assert_eq!(workspace.selection_count(), 0);
            assert!(workspace.show_inspector);
            assert_eq!(workspace.generation, generation);
        } else {
            workspace.answer_context_menu(None, &context);
        }
    }
}

#[test]
fn windows_inspector_counts_unique_files_not_last_focused_or_overlapping_rows() {
    let fixture = Fixture::new(b"unused");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"A/first.txt", b"first"),
            (b"A/sub/second.txt", b"xx"),
            (b"AB/third.txt", b"333"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    workspace.show_inspector = true;
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.selected = Some(0);
    workspace.selected_entries = BTreeSet::from([0, 2]);
    let size = egui::vec2(1280.0, 800.0);
    let frame = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    assert!(painted_text_rect(&frame, "2 items selected").is_some());
    assert!(painted_text_rect(&frame, "8 bytes").is_some());
    workspace.selected_folders = BTreeSet::from(["A/".into(), "A/sub/".into()]);
    let frame = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    assert!(painted_text_rect(&frame, "4 items selected").is_some());
    assert!(painted_text_rect(&frame, "10 bytes").is_some());
    assert!(painted_text_rect(&frame, "3 files").is_some());
    workspace.selected_entries.remove(&2);
    workspace.selected_folders.clear();
    let frame = native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    assert!(painted_text_rect(&frame, "first.txt").is_some());
    assert!(painted_text_rect(&frame, "4 items selected").is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_information_keeps_the_saved_record_above_sha256_in_a_compact_window() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Mac);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), &context);
    workspace.run_menu_command(
        MenuCommand::ShowChecksum(ChecksumAlgorithm::Sha256),
        &context,
    );
    let document = workspace.document.clone().unwrap();
    let entry = &document.snapshot.entries[0];
    let recorded = format!("{:08x}", entry.recorded_crc32().unwrap());
    let size = egui::vec2(900.0, 580.0);
    let _ = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let (_, inspector) = painted_text_rect(&output, "Compute").expect("SHA-256 controls");
    let left = inspector.left();
    assert!(left > size.x * 0.5);
    let visible = |label: &str| {
        let matches = painted_text_rects(&output, label);
        let &(rect, clip) = matches
            .iter()
            .find(|(rect, _)| rect.left() >= left)
            .unwrap_or_else(|| panic!("Missing {label} in Information at {left}: {matches:?}"));
        // The text origin snaps to the nearest pixel while its advance
        // still includes the fractional width of the final character.
        assert!(
            clip.expand(0.5).contains_rect(rect),
            "{label} clipped at {rect:?} in {clip:?}"
        );
        rect
    };
    let compute = visible("Compute");
    for label in [
        "guide.txt",
        "Kind",
        "Size",
        "Compressed",
        "Method",
        "Encryption",
        "Recorded CRC32",
        &recorded,
    ] {
        let field = visible(label);
        assert!(
            field.bottom() < compute.top(),
            "{label} must precede Compute"
        );
    }
    visible("Reads the complete saved file.");
    workspace.start_entry_hash(entry.id, &context);
    finish_job(&mut workspace);
    let hash = workspace
        .entry_hash(entry.id)
        .unwrap()
        .sha256
        .clone()
        .unwrap();
    let result = native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    let (digest, clip) = painted_text_rect(&result, &hash).expect("complete digest");
    assert!(clip.contains_rect(digest), "{digest:?} outside {clip:?}");
    assert!(painted_text_rect(&result, &recorded).is_some());
}

#[cfg(target_os = "macos")]
#[test]
fn inspector_info_contains_the_selected_checksum_and_deselect_returns_to_overview() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), &context);
    let size = egui::vec2(1280.0, 800.0);
    let info = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    assert!(painted_text_rect(&info, "Archive metadata").is_some());
    assert!(painted_text_rect(&info, "CRC32").is_some());
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::COMMAND, &context);
    assert_eq!(workspace.selection_count(), 0);
    assert_eq!(workspace.inspector_tab, 0);
    let overview = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    assert!(painted_text_rect(&overview, "Archive info").is_some());
}

#[test]
fn a_checksum_without_crc32_is_reported_as_verified_data() {
    let mut fixture = Fixture::new(b"unused.txt");
    fixture.path.set_file_name("note.txt.xz");
    let row = include_str!("../../../tests/fixtures/stream-corpus.txt")
        .lines()
        .find(|row| row.starts_with("xz/crc64.xz "))
        .unwrap();
    let hex = row.split_whitespace().nth(3).unwrap();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    fs::write(&fixture.path, bytes).unwrap();

    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let document = workspace.document.clone().unwrap();
    let entry = &document.snapshot.entries[0];
    assert!(entry.recorded_crc32().is_none());
    workspace.select_row_key(&RowKey::Entry(entry.id), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let preview = &workspace.preview.as_ref().unwrap().preview;
    assert!(preview.crc32_verified, "the provider checked the CRC64");
    assert_eq!(
        workspace.status,
        format!("Previewed {} bytes · Data verified", preview.bytes.len())
    );

    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        workspace.checksum_bar(ui, &document)
    });
    output.textures_delta.clear();
    assert!(painted_text_rect(&output, "Not recorded").is_some());
    assert!(painted_text_rect(&output, "Verified").is_none());

    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.test_verdict(entry.id),
        Some(&arcforge_core::archive::EntryVerdict::Verified { bytes: 10_440 })
    );
    if cfg!(target_os = "macos") {
        let alert = workspace
            .test_alert()
            .expect("native test completion report");
        assert_eq!(
            alert.detail,
            "ArcForge verified the entries using the archive's integrity checks."
        );
    }
}

#[test]
fn windows_history_menu_cancels_and_revisits_the_exact_step_without_losing_forward() {
    let fixture = Fixture::new(b"Photos/May/a.png");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    for folder in [Some("Photos/"), None, Some("Photos/May/")] {
        workspace.navigate(folder.map(str::to_owned), &context);
        finish_job(&mut workspace);
    }
    let initial = workspace.history.clone();
    let open = |workspace: &mut ArchiveWorkspace, forward: bool| {
        let document = workspace.document.clone().unwrap();
        let mut pos = egui::Pos2::ZERO;
        for pressed in [None, Some(true), Some(false)] {
            let mut input = egui::RawInput::default();
            if let Some(pressed) = pressed {
                input.events.push(egui::Event::PointerMoved(pos));
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let mut output = context.run_ui(input, |ui| {
                ui.horizontal(|ui| {
                    let advance = ICON_BUTTON_WIDTH + ui.spacing().item_spacing.x;
                    pos = ui.next_widget_position()
                        + egui::vec2(if forward { advance + 10.0 } else { 10.0 }, 12.0);
                    workspace.navigation_breadcrumbs(ui, &document);
                });
            });
            output.textures_delta.clear();
        }
        workspace.take_context_menu()
    };
    assert!(open(&mut workspace, false).is_none());
    workspace.windows_workspace = true;
    let menu = open(&mut workspace, false).expect("native Back history");
    assert_eq!(menu.entries.len(), 3);
    assert!(matches!(menu.entry(1), Some(MenuEntry::Item { title, .. }) if title == "Photos"));
    workspace.answer_context_menu(None, &context);
    assert_eq!(workspace.history, initial);
    assert!(open(&mut workspace, false).is_some());
    workspace.answer_context_menu(Some(2), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.history.index(), 0);
    assert!(workspace.applied_folder.is_none());
    assert_eq!(workspace.history.steps(), initial.steps());
    let forward = open(&mut workspace, true).expect("native Forward history");
    assert_eq!(forward.entries.len(), 3);
    workspace.answer_context_menu(Some(2), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.history, initial);
    assert_eq!(workspace.applied_folder.as_deref(), Some("Photos/May/"));
    assert!(open(&mut workspace, false).is_some());
    workspace.source_changed = true;
    workspace.answer_context_menu(Some(1), &context);
    assert_eq!(workspace.history, initial);
}

#[test]
fn mouse_back_and_forward_buttons_follow_archive_folder_history() {
    let fixture = Fixture::new(b"Folder/guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.navigate(Some("Folder/".into()), &context);
    finish_job(&mut workspace);
    let size = egui::vec2(1280.0, 620.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let pointer = workspace.list_rect.unwrap().center();
    click_workspace(
        &context,
        &mut workspace,
        size,
        pointer,
        egui::PointerButton::Extra1,
        2,
    );
    finish_job(&mut workspace);
    assert!(workspace.applied_folder.is_none());
    click_workspace(
        &context,
        &mut workspace,
        size,
        pointer,
        egui::PointerButton::Extra2,
        5,
    );
    finish_job(&mut workspace);
    assert_eq!(workspace.applied_folder.as_deref(), Some("Folder/"));
}

#[test]
fn desktop_go_menu_opens_the_selected_folder_and_ascends_one_level() {
    use egui::{Key, KeyboardShortcut, Modifiers, os::OperatingSystem};

    let fixture = Fixture::new(b"Documents/Nested/Guide.txt");
    let context = egui::Context::default();
    context.set_os(OperatingSystem::Windows);
    let mut workspace = opened_workspace(&fixture, &context);
    let size = egui::vec2(1280.0, 620.0);

    let go_item = |workspace: &ArchiveWorkspace, title: &str| {
        workspace
            .desktop_menus()
            .into_iter()
            .find_map(|menu| match menu {
                MenuEntry::Submenu { title, entries, .. } if title == "Go" => Some(entries),
                _ => None,
            })
            .expect("Go menu")
            .into_iter()
            .find_map(|item| match item {
                MenuEntry::Item {
                    title: label,
                    enabled,
                    shortcut: Some(shortcut),
                    command: MenuCommand::Workspace(command),
                    ..
                } if label == crate::new_archive::platform_case(title) => {
                    Some((enabled, shortcut, command))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing Go menu item: {title}"))
    };
    let press = |workspace: &mut ArchiveWorkspace, frame, key, modifiers| {
        native_workspace_frame_with(
            &context,
            workspace,
            size,
            frame,
            archive_key(key, modifiers),
            modifiers,
        );
        finish_job(workspace);
    };
    assert!(!go_item(&workspace, "Open").0);
    assert!(!go_item(&workspace, "Enclosing Folder").0);
    workspace.select_row_key(
        &RowKey::Folder("Documents/".into()),
        Modifiers::NONE,
        &context,
    );
    let (enabled, shortcut, open) = go_item(&workspace, "Open");
    assert!(enabled);
    assert_eq!(shortcut, KeyboardShortcut::new(Modifiers::NONE, Key::Enter));
    workspace.dispatch_command(open, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.applied_folder.as_deref(), Some("Documents/"));
    assert_eq!(workspace.selection_count(), 0);

    let frame = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let (nested, _) = painted_text_rect(&frame, "Nested").expect("Nested folder row");
    click_workspace(
        &context,
        &mut workspace,
        size,
        nested.center(),
        egui::PointerButton::Primary,
        2,
    );
    assert!(go_item(&workspace, "Open").0);
    press(&mut workspace, 5, Key::Enter, Modifiers::NONE);
    assert_eq!(
        workspace.applied_folder.as_deref(),
        Some("Documents/Nested/")
    );
    workspace.select_row_key(&RowKey::Entry(0), Modifiers::NONE, &context);
    finish_job(&mut workspace);
    // A file opens as with a double-click (#1057).
    assert!(go_item(&workspace, "Open").0);
    let (enabled, shortcut, _) = go_item(&workspace, "Enclosing Folder");
    assert!(enabled);
    assert_eq!(
        shortcut,
        KeyboardShortcut::new(Modifiers::ALT, Key::ArrowUp)
    );
    press(
        &mut workspace,
        6,
        Key::ArrowUp,
        Modifiers::ALT | Modifiers::SHIFT,
    );
    assert_eq!(
        workspace.applied_folder.as_deref(),
        Some("Documents/Nested/")
    );
    press(&mut workspace, 7, Key::ArrowUp, Modifiers::ALT);
    assert_eq!(workspace.applied_folder.as_deref(), Some("Documents/"));
    assert_eq!(workspace.selection_count(), 0);
    press(&mut workspace, 8, Key::ArrowLeft, Modifiers::ALT);
    assert_eq!(
        workspace.applied_folder.as_deref(),
        Some("Documents/Nested/")
    );
    workspace.dispatch_command(WorkspaceCommand::FocusSearch, &context);
    native_workspace_frame(&context, &mut workspace, size, 9, vec![]);
    assert!(context.text_edit_focused());
    press(&mut workspace, 10, Key::ArrowUp, Modifiers::ALT);
    assert_eq!(
        workspace.applied_folder.as_deref(),
        Some("Documents/Nested/")
    );
    let (enabled, _, enclosing) = go_item(&workspace, "Enclosing Folder");
    assert!(enabled);
    workspace.dispatch_command(enclosing, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.applied_folder.as_deref(), Some("Documents/"));

    workspace.navigate(None, &context);
    finish_job(&mut workspace);
    workspace.toggle_folder("Documents/".into(), &context);
    finish_job(&mut workspace);
    workspace.select_row_key(
        &RowKey::Folder("Documents/Nested/".into()),
        Modifiers::NONE,
        &context,
    );
    assert!(go_item(&workspace, "Open").0);
    // Documents closes over the selected folder. Open has nothing to act on,
    // and the enclosing folder does not take the selection instead.
    workspace.toggle_folder("Documents/".into(), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.selection_count(), 0);
    assert_eq!(workspace.selected_folder, None);
    assert!(!go_item(&workspace, "Open").0);
    assert!(!go_item(&workspace, "Enclosing Folder").0);
}

#[test]
fn desktop_history_shortcuts_share_menu_state_and_leave_text_editing_alone() {
    use egui::{Event, Key, KeyboardShortcut, Modifiers, os::OperatingSystem};

    let fixture = Fixture::new(b"Folder/guide.txt");
    let size = egui::vec2(1280.0, 620.0);
    for os in [OperatingSystem::Windows, OperatingSystem::Nix] {
        let context = egui::Context::default();
        context.set_os(os);
        let mut workspace = opened_workspace(&fixture, &context);
        let assert_go_menu = |workspace: &ArchiveWorkspace, back, forward| {
            let menus = workspace.desktop_menus();
            let entries = menus
                .iter()
                .find_map(|menu| match menu {
                    MenuEntry::Submenu { title, entries, .. } if title == "Go" => Some(entries),
                    _ => None,
                })
                .expect("Go menu");
            for (entry, (title, key, command, available)) in entries.iter().zip([
                ("Back", Key::ArrowLeft, WorkspaceCommand::GoBack, back),
                (
                    "Forward",
                    Key::ArrowRight,
                    WorkspaceCommand::GoForward,
                    forward,
                ),
            ]) {
                assert!(
                    matches!(entry,
                        MenuEntry::Item {
                            title: label, enabled, shortcut: Some(shortcut),
                            command: MenuCommand::Workspace(action), ..
                        } if label == title && *enabled == available && *action == command
                            && *shortcut == KeyboardShortcut::new(Modifiers::ALT, key)
                    ),
                    "unexpected {title} menu entry: {entry:?}"
                );
            }
            assert_eq!(entries.len(), 4);
        };
        let press = |workspace: &mut ArchiveWorkspace, frame, keys: &[Key], modifiers| {
            native_workspace_frame_with(
                &context,
                workspace,
                size,
                frame,
                keys.iter()
                    .flat_map(|&key| {
                        [true, false].map(|pressed| Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers,
                        })
                    })
                    .collect(),
                modifiers,
            );
            finish_job(workspace);
        };
        assert_go_menu(&workspace, false, false);
        workspace.navigate(Some("Folder/".into()), &context);
        finish_job(&mut workspace);
        assert_go_menu(&workspace, true, false);
        native_workspace_frame(&context, &mut workspace, size, 1, vec![]);

        press(
            &mut workspace,
            2,
            &[Key::ArrowLeft],
            Modifiers::ALT | Modifiers::SHIFT,
        );
        assert_eq!(workspace.applied_folder.as_deref(), Some("Folder/"));
        press(&mut workspace, 3, &[Key::ArrowLeft], Modifiers::ALT);
        assert!(workspace.applied_folder.is_none());
        assert_go_menu(&workspace, false, true);
        // A disabled Back must not swallow a Forward that arrived in the same frame.
        press(
            &mut workspace,
            4,
            &[Key::ArrowLeft, Key::ArrowRight],
            Modifiers::ALT,
        );
        assert_eq!(workspace.applied_folder.as_deref(), Some("Folder/"));

        workspace.dispatch_command(WorkspaceCommand::FocusSearch, &context);
        native_workspace_frame(&context, &mut workspace, size, 5, vec![]);
        assert!(context.text_edit_focused());
        press(&mut workspace, 6, &[Key::ArrowLeft], Modifiers::ALT);
        assert!(context.text_edit_focused());
        assert_eq!(workspace.applied_folder.as_deref(), Some("Folder/"));
    }
}

#[test]
fn columns_menu_keeps_name_and_switches_packed_column() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let before = workspace.column_mask;
    workspace.set_native_context_menus(true);
    workspace.open_context_menu(
        columns::menu(
            None,
            workspace.column_order,
            workspace.column_mask,
            workspace.auto_size_columns,
            false,
            false,
        ),
        egui::Pos2::ZERO,
    );
    let menu = workspace.take_context_menu().unwrap();
    let name = menu.entries.iter().find(|line| {
        matches!(
            line,
            MenuEntry::Item {
                command: MenuCommand::Workspace(WorkspaceCommand::ToggleColumn(Column::Name)),
                ..
            }
        )
    });
    assert!(matches!(
        name,
        Some(MenuEntry::Item {
            enabled: false,
            checked: Some(true),
            ..
        })
    ));
    let packed = menu.entries.iter().position(|line| {
        matches!(
            line,
            MenuEntry::Item {
                command: MenuCommand::Workspace(WorkspaceCommand::ToggleColumn(Column::Packed)),
                ..
            }
        )
    });
    workspace.answer_context_menu(packed, &context);
    assert_eq!(workspace.column_mask, before ^ Column::Packed.bit());
    assert_ne!(workspace.column_mask & Column::Name.bit(), 0);
}

#[test]
fn total_size_counts_the_conventional_metadata_companion() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"example/entry.txt", b"entry"),
            (b"__MACOSX/example/._entry.txt", b"metadata"),
        ]),
    )
    .unwrap();
    let document = fixture.document();
    let row = ViewRow {
        column: None,
        entry: Some(0),
        folder: None,
        depth: 0,
        enclosed: 0,
    };
    assert_eq!(columns::cell(&document, row, Column::Size), "5 B");
    assert_eq!(columns::cell(&document, row, Column::TotalSize), "13 B");
}

#[test]
fn extraction_waits_for_the_native_metadata_choice_before_submitting_work() {
    let fixture = Fixture::new(b"item.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    workspace.extraction.placement = Placement::NewDirectory;
    let destination = workspace.extraction.target();

    workspace.start_extraction(&context);

    assert!(
        workspace.current.is_none(),
        "the worker started before the choice"
    );
    assert!(!destination.exists());
    assert!(
        workspace.hold_window_close(),
        "the native decision owns the window"
    );
}

fn start_default_extraction(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    workspace.start_extraction(context);
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), context);
}

impl Fixture {
    fn new(name: &[u8]) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "arcforge-ui-{}-{}",
            std::process::id(),
            NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).expect("create isolated fixture directory");
        let path = directory.join("fixture.zip");
        fs::write(&path, stored_zip(name, b"Fixture preview\n")).expect("write fixture");
        Self { directory, path }
    }

    fn document(&self) -> Arc<PreparedDocument> {
        let cancel = CancellationToken::new();
        let snapshot = open_archive(
            &self.path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
        )
        .expect("open fixture");
        Arc::new(PreparedDocument::new(snapshot, &cancel).expect("prepare fixture"))
    }

    fn name_evidence() -> Self {
        let fixture = Self::new(b"placeholder.txt");
        let hex: String = include_str!("../../../tests/fixtures/zip-name-evidence.hex")
            .split_whitespace()
            .collect();
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
            .collect();
        fs::write(&fixture.path, bytes).unwrap();
        fixture
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn stored_zip(name: &[u8], contents: &[u8]) -> Vec<u8> {
    stored_zip_entries(&[(name, contents)])
}

fn stored_zip_entries(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
    stored_zip_entries_with_flags(
        &entries
            .iter()
            .map(|(name, contents)| (*name, *contents, 0))
            .collect::<Vec<_>>(),
    )
}

fn stored_zip_entries_with_flags(entries: &[(&[u8], &[u8], u16)]) -> Vec<u8> {
    stored_zip_records(entries, None)
}

fn stored_zip_records(
    entries: &[(&[u8], &[u8], u16)],
    utc_and_mode: Option<(u32, u32)>,
) -> Vec<u8> {
    stored_zip_records_with_access(entries, utc_and_mode, None)
}

/// With `access`, each extended timestamp also holds an access time.
fn stored_zip_records_with_access(
    entries: &[(&[u8], &[u8], u16)],
    utc_and_mode: Option<(u32, u32)>,
    access: Option<u32>,
) -> Vec<u8> {
    fn u16le(output: &mut Vec<u8>, value: u16) {
        output.extend(value.to_le_bytes());
    }
    fn u32le(output: &mut Vec<u8>, value: u32) {
        output.extend(value.to_le_bytes());
    }
    let mut bytes = Vec::new();
    let mut directory = Vec::new();
    let mut extra = Vec::new();
    if let Some((seconds, _)) = utc_and_mode {
        u16le(&mut extra, 0x5455);
        u16le(&mut extra, if access.is_some() { 9 } else { 5 });
        extra.push(if access.is_some() { 3 } else { 1 });
        u32le(&mut extra, seconds);
        if let Some(access) = access {
            u32le(&mut extra, access);
        }
    }
    let extra_size = u16::try_from(extra.len()).expect("small extra field");
    let made_by = if utc_and_mode.is_some() { 0x0314 } else { 20 };
    let attributes = utc_and_mode.map_or(0, |(_, mode)| mode << 16);
    for (name, contents, flags) in entries {
        let size = u32::try_from(contents.len()).expect("small fixture");
        let name_size = u16::try_from(name.len()).expect("small fixture name");
        let mut crc = !0u32;
        for byte in *contents {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & (0u32.wrapping_sub(crc & 1)));
            }
        }
        crc = !crc;
        let offset = u32::try_from(bytes.len()).expect("small entry offset");
        u32le(&mut bytes, 0x0403_4b50);
        for value in [20, *flags, 0, 0, 0] {
            u16le(&mut bytes, value);
        }
        for value in [crc, size, size] {
            u32le(&mut bytes, value);
        }
        u16le(&mut bytes, name_size);
        u16le(&mut bytes, extra_size);
        bytes.extend_from_slice(name);
        bytes.extend_from_slice(&extra);
        bytes.extend_from_slice(contents);
        u32le(&mut directory, 0x0201_4b50);
        for value in [made_by, 20, *flags, 0, 0, 0] {
            u16le(&mut directory, value);
        }
        for value in [crc, size, size] {
            u32le(&mut directory, value);
        }
        for value in [name_size, extra_size, 0, 0, 0] {
            u16le(&mut directory, value);
        }
        u32le(&mut directory, attributes);
        u32le(&mut directory, offset);
        directory.extend_from_slice(name);
        directory.extend_from_slice(&extra);
    }
    let central_offset = u32::try_from(bytes.len()).expect("small central offset");
    let central_size = u32::try_from(directory.len()).expect("small central size");
    bytes.extend(directory);
    let count = u16::try_from(entries.len()).expect("small fixture entry count");
    u32le(&mut bytes, 0x0605_4b50);
    for value in [0, 0, count, count] {
        u16le(&mut bytes, value);
    }
    u32le(&mut bytes, central_size);
    u32le(&mut bytes, central_offset);
    u16le(&mut bytes, 0);
    bytes
}

fn document_reply(ticket: Ticket, document: Arc<PreparedDocument>) -> Reply {
    Reply {
        ticket,
        result: Ok(Completed::Document {
            rows: document
                .view_rows(
                    "",
                    None,
                    ViewMode::Outline,
                    &BTreeSet::new(),
                    &CancellationToken::new(),
                )
                .expect("outline rows"),
            document,
            query: String::new(),
            mode: ViewMode::Outline,
        }),
    }
}

fn preview(entry: EntryId) -> PreparedPreview {
    PreparedPreview::new(
        EntryPreviewPayload {
            entry_id: entry,
            bytes: Arc::new(b"hi".to_vec()),
            crc32_verified: true,
        },
        None,
        None,
        &CancellationToken::new(),
    )
    .expect("prepare preview fixture")
}

fn controlled_picker(
    generation: u64,
    context: &egui::Context,
) -> (
    PendingNativePicker,
    std::sync::mpsc::SyncSender<Option<PathBuf>>,
) {
    let (send, receive) = std::sync::mpsc::sync_channel::<Option<PathBuf>>(1);
    let future = std::future::poll_fn(move |_| match receive.try_recv() {
        Ok(path) => Poll::Ready(Ok(path.map(|path| crate::Picked::paths(vec![path])))),
        Err(std::sync::mpsc::TryRecvError::Empty) => Poll::Pending,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Poll::Ready(Ok(None)),
    });
    (
        PendingNativePicker {
            generation,
            purpose: NativePickerPurpose::OpenArchive,
            future: Box::pin(future),
            waker: Waker::from(Arc::new(PickerRepaint(context.clone()))),
        },
        send,
    )
}

fn choose_extraction_parent(workspace: &mut ArchiveWorkspace, scope: ExtractionScope) {
    let context = egui::Context::default();
    let parent = workspace
        .document
        .as_ref()
        .expect("archive for extraction")
        .snapshot
        .path()
        .parent()
        .expect("archive parent")
        .to_path_buf();
    workspace.open_extraction(scope);
    let purpose = workspace
        .native_picker_request
        .take()
        .expect("native parent chooser requested");
    assert!(matches!(
        purpose,
        NativePickerPurpose::ExtractionParent { .. }
    ));
    let (mut picker, result) = controlled_picker(workspace.generation, &context);
    picker.purpose = purpose;
    workspace.native_picker = Some(picker);
    result
        .send(Some(parent))
        .expect("choose an existing parent");
    workspace.poll_native_picker(&context);
    assert!(workspace.extraction.open);
}

#[test]
fn workspace_exposes_operation_results_and_errors_through_the_live_region() {
    use egui::accesskit::{Live, Role};

    let context = egui::Context::default();
    context.enable_accesskit();
    let fixture = Fixture::new(b"selected.txt");
    let mut workspace = ArchiveWorkspace {
        document: Some(fixture.document()),
        status: "Extraction complete".into(),
        ..ArchiveWorkspace::default()
    };
    let frame = |workspace: &mut ArchiveWorkspace, index, label, role, live| {
        let output = native_workspace_frame(
            &context,
            workspace,
            egui::vec2(900.0, 660.0),
            index,
            Vec::new(),
        );
        let update = output.platform_output.accesskit_update.unwrap();
        let mut announcements = update.nodes.iter().filter(|(_, node)| {
            // Native adapters omit text runs as standalone elements.
            (node.label() == Some(label) || node.value() == Some(label))
                && !node.is_hidden()
                && node.role() != Role::TextRun
        });
        let (id, node) = announcements.next().expect("the status is accessible");
        assert_eq!((node.role(), node.live()), (role, live), "{label}");
        assert!(
            announcements.next().is_none(),
            "the status is exposed only once"
        );
        assert!(
            update
                .nodes
                .iter()
                .any(|(_, parent)| parent.children().contains(id)),
            "the announcement belongs to the window tree"
        );
        assert_ne!(update.focus, *id);
        *id
    };
    let id = frame(
        &mut workspace,
        1,
        "Extraction complete",
        Role::Status,
        Some(Live::Polite),
    );
    let reason = "Desktop portal unavailable";
    let error = "Could not open the file chooser: Desktop portal unavailable";
    workspace.report_native_picker_failure(reason);
    assert_eq!(
        frame(&mut workspace, 2, error, Role::Alert, Some(Live::Assertive)),
        id
    );
    assert_eq!(
        frame(&mut workspace, 3, error, Role::Alert, Some(Live::Assertive)),
        id
    );
    workspace.report_native_picker_failure(reason);
    assert_ne!(
        frame(&mut workspace, 4, error, Role::Alert, Some(Live::Assertive)),
        id
    );
    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    assert!(workspace.document.is_none());
    frame(
        &mut workspace,
        5,
        "Archive closed.",
        Role::Status,
        Some(Live::Polite),
    );
}

#[test]
fn native_picker_failure_reports_the_error_and_keeps_the_current_selection() {
    let fixture = Fixture::new(b"selected.txt");
    let document = fixture.document();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        document: Some(document.clone()),
        selected: Some(0),
        selected_entries: BTreeSet::from([0]),
        preview: Some(preview(0)),
        ..Default::default()
    };
    workspace.native_picker = Some(PendingNativePicker {
        generation: workspace.generation,
        purpose: NativePickerPurpose::OpenArchive,
        future: Box::pin(std::future::ready(Err("Desktop portal unavailable".into()))),
        waker: Waker::noop().clone(),
    });
    workspace.poll_native_picker(&context);
    assert!(!workspace.native_picker_pending());
    assert_eq!(
        workspace.error.as_deref(),
        Some("Could not open the file chooser: Desktop portal unavailable")
    );
    assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &document));
    assert_eq!(workspace.selected, Some(0));
    assert_eq!(workspace.selected_entries, BTreeSet::from([0]));
    assert!(workspace.preview.is_some());
    assert!(workspace.worker.is_none());
}

#[test]
fn native_picker_cancel_preserves_document_selection_preview_and_pending_job() {
    let fixture = Fixture::new(b"selected.txt");
    let document = fixture.document();
    let context = egui::Context::default();
    let current = Ticket {
        generation: 3,
        request: 4,
    };
    let mut workspace = ArchiveWorkspace {
        document: Some(document.clone()),
        selected: Some(0),
        selected_entries: BTreeSet::from([0]),
        preview: Some(preview(0)),
        generation: 3,
        request: 4,
        current: Some(current),
        status: "Current archive remains open".into(),
        ..Default::default()
    };
    workspace.request_open_archive();
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::OpenArchive)
    );
    assert!(
        !workspace.show_open_path,
        "normal Open never shows the path form"
    );
    let (picker, result) = controlled_picker(3, &context);
    workspace.native_picker_request = None;
    workspace.native_picker = Some(picker);
    workspace.poll_native_picker(&context);
    assert!(workspace.native_picker.is_some());
    workspace.request_open_archive();
    assert!(
        workspace.native_picker_request.is_none(),
        "a second Open must not queue another picker"
    );
    result.send(None).expect("cancel native picker");
    workspace.poll_native_picker(&context);
    assert!(workspace.native_picker.is_none());
    assert!(Arc::ptr_eq(
        workspace.document.as_ref().expect("same document"),
        &document
    ));
    assert_eq!(workspace.selected, Some(0));
    assert_eq!(workspace.selected_entries, BTreeSet::from([0]));
    assert_eq!(
        workspace
            .preview
            .as_ref()
            .expect("retained preview")
            .preview
            .bytes
            .as_slice(),
        b"hi"
    );
    assert_eq!(workspace.current, Some(current));
    assert_eq!(workspace.status, "Current archive remains open");
    assert!(workspace.error.is_none());
    assert!(workspace.worker.is_none(), "cancel performs no archive I/O");
}

#[test]
fn stale_native_picker_cannot_replace_a_newer_archive_or_reopen_a_closed_one() {
    let first = Fixture::new(b"first.txt");
    let second = Fixture::new(b"second.txt");
    let first_document = first.document();
    let second_document = second.document();
    let context = egui::Context::default();
    for open_newer in [true, false] {
        let (worker, incoming, _outgoing) = Worker::test_channels();
        let (picker, result) = controlled_picker(3, &context);
        let mut workspace = ArchiveWorkspace {
            worker: Some(worker),
            document: Some(first_document.clone()),
            generation: 3,
            native_picker: Some(picker),
            ..Default::default()
        };
        if open_newer {
            workspace.open(second.path.clone(), &context);
            let request = incoming.try_recv().expect("newer open request");
            workspace.apply(document_reply(request.ticket, second_document.clone()));
        } else {
            workspace.close(&egui::Context::default());
        }
        let generation = workspace.generation;
        result
            .send(Some(first.path.clone()))
            .expect("complete old chooser");
        workspace.poll_native_picker(&context);
        assert!(workspace.native_picker.is_none());
        assert_eq!(workspace.generation, generation);
        assert!(
            incoming.try_recv().is_err(),
            "a stale selection must not enqueue an open"
        );
        if open_newer {
            assert!(Arc::ptr_eq(
                workspace.document.as_ref().expect("newer document remains"),
                &second_document,
            ));
        } else {
            assert!(workspace.document.is_none());
        }
    }
}

#[test]
fn native_picker_passes_the_exact_native_path_to_the_archive_worker() {
    #[cfg(unix)]
    let path = {
        use std::os::unix::ffi::OsStringExt;
        PathBuf::from(std::ffi::OsString::from_vec(b"/archive-\xff.zip".to_vec()))
    };
    #[cfg(windows)]
    let path = {
        use std::os::windows::ffi::OsStringExt;
        PathBuf::from(std::ffi::OsString::from_wide(&[
            67, 58, 92, 97, 114, 99, 104, 105, 118, 101, 45, 0xd800, 46, 122, 105, 112,
        ]))
    };
    #[cfg(not(any(unix, windows)))]
    let path = PathBuf::from("archive-Привет.zip");
    let context = egui::Context::default();
    let (worker, incoming, _outgoing) = Worker::test_channels();
    let (picker, result) = controlled_picker(2, &context);
    let mut workspace = ArchiveWorkspace {
        worker: Some(worker),
        generation: 2,
        native_picker: Some(picker),
        ..Default::default()
    };
    result
        .send(Some(PathBuf::from(rfd::FileHandle::from(path.clone()))))
        .expect("select native path");
    workspace.poll_native_picker(&context);
    let request = incoming.try_recv().expect("archive open request");
    match request.task {
        Task::Open { path: actual, .. } => assert_eq!(actual, path),
        _ => panic!("the picker must submit the selected archive path"),
    }
    assert_eq!(workspace.generation, 3);
    assert!(workspace.native_picker.is_none());
}

#[test]
fn unavailable_native_parent_reports_an_error_without_replacing_the_archive() {
    struct MissingNativeParent;
    impl HasWindowHandle for MissingNativeParent {
        fn window_handle(
            &self,
        ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
            Err(raw_window_handle::HandleError::NotSupported)
        }
    }
    impl HasDisplayHandle for MissingNativeParent {
        fn display_handle(
            &self,
        ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
            Err(raw_window_handle::HandleError::NotSupported)
        }
    }
    let fixture = Fixture::new(b"entry.txt");
    let document = fixture.document();
    let mut workspace = ArchiveWorkspace {
        document: Some(document.clone()),
        ..Default::default()
    };
    workspace.request_open_archive();
    workspace.service_native_picker(&MissingNativeParent, &egui::Context::default());
    assert!(
        workspace
            .error
            .as_deref()
            .is_some_and(|message| message.contains("file chooser"))
    );
    assert!(Arc::ptr_eq(
        workspace.document.as_ref().expect("retained archive"),
        &document
    ));
    assert!(!workspace.native_picker_pending());
    assert!(
        !workspace.show_open_path,
        "failure must not silently replace the native picker with a form"
    );
    assert!(workspace.worker.is_none());
}

#[test]
fn native_extraction_parent_cancellation_preserves_the_previous_result_and_requires_review() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let (worker, _worker_requests, _outgoing) = Worker::test_channels();
    let mut workspace = ArchiveWorkspace {
        worker: Some(worker),
        document: Some(fixture.document()),
        selected: Some(0),
        selected_entries: BTreeSet::from([0]),
        extraction: ExtractionDialog {
            state: ExtractionState::Finished(Ok(Box::new(extraction_report(
                ExtractionStatus::Completed,
            )))),
            ..Default::default()
        },
        ..Default::default()
    };
    // Extractions run as queued operations (#46).
    let incoming = hold_jobs(&mut workspace);
    workspace.open_extraction(ExtractionScope::Selected);
    assert!(
        !workspace.extraction.open,
        "the native chooser precedes the new-folder review"
    );
    let purpose = workspace
        .native_picker_request
        .take()
        .expect("native parent request");
    let (mut picker, result) = controlled_picker(workspace.generation, &context);
    picker.purpose = purpose;
    workspace.native_picker = Some(picker);
    result.send(None).expect("cancel parent selection");
    workspace.poll_native_picker(&context);
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Finished(Ok(_))
    ));
    assert_eq!(workspace.selected_entries, BTreeSet::from([0]));
    assert!(incoming.try_recv().is_err());

    choose_extraction_parent(&mut workspace, ExtractionScope::Selected);
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Editing
    ));
    assert_eq!(
        workspace.extraction.destination,
        fixture.directory.join("fixture-extracted")
    );
    assert!(
        incoming.try_recv().is_err(),
        "choosing the parent must not write any files"
    );
    workspace.extraction.placement = Placement::NewDirectory;
    for name in [
        "",
        ".",
        "..",
        "../output",
        "nested/output",
        "nested\\output",
    ] {
        workspace.extraction.name_input = name.into();
        start_default_extraction(&mut workspace, &context);
        assert!(
            incoming.try_recv().is_err(),
            "invalid child name must not start extraction: {name:?}"
        );
        assert!(matches!(
            workspace.extraction.state,
            ExtractionState::Editing
        ));
    }
    workspace.extraction.name_input = "chosen-output".into();
    workspace.extraction.destination = fixture.directory.join("chosen-output");
    start_default_extraction(&mut workspace, &context);
    match incoming
        .try_recv()
        .expect("explicitly confirmed extraction")
        .task
    {
        Task::Extract {
            destination,
            selection,
            ..
        } => {
            assert_eq!(destination, fixture.directory.join("chosen-output"));
            assert_eq!(selection, ExtractionSelection::Entries(vec![0]));
        }
        _ => panic!("confirmation must reach the extraction worker"),
    }
}

#[test]
fn native_toolbar_commands_expose_only_available_operations() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let empty = workspace.toolbar_state();
    assert!(empty.can_open);
    assert!(!empty.can_close && !empty.can_extract_all && !empty.can_test);
    workspace.dispatch_command(WorkspaceCommand::OpenArchive, &context);
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::OpenArchive)
    );
    assert!(!workspace.show_open_path);
    assert!(!workspace.toolbar_state().can_open);
    workspace.native_picker_request = None;
    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert!(
        workspace.show_open_path,
        "path input requires the deliberate advanced command"
    );
    workspace.dispatch_command(WorkspaceCommand::OpenArchive, &context);
    assert!(!workspace.show_open_path);
}

#[test]
fn open_by_path_does_not_draw_a_second_prompt_in_the_appkit_workspace() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_toolbar_attached(true);
    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert_eq!(workspace.native_open_path_draft(), Some(OsStr::new("")));
    assert!(!workspace.toolbar_state().can_open);
    assert!(!frame(&mut workspace).contains("Open by path"));
}

#[test]
fn windows_menu_buttons_only_intercept_clicks_on_their_own_trigger() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"first.txt");
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    let bounds = egui::Rect::from_min_size(egui::pos2(45., 28.), egui::vec2(80., 30.));
    workspace.open_choice_menu_in(
        egui::ViewportId::ROOT,
        workspace.background_menu(),
        bounds,
        egui::Id::unique("view"),
    );
    assert_eq!(workspace.windows_menu_trigger(), None);
    assert_eq!(
        workspace.take_context_menu().unwrap().anchor,
        bounds.left_bottom()
    );
    assert_eq!(workspace.windows_menu_trigger(), Some(bounds));
    workspace.answer_context_menu(None, &context);
    assert_eq!(workspace.windows_menu_trigger(), None);
    workspace.caption.headings = vec![bounds];
    workspace.open_desktop_menu(
        desktop_menu::DesktopMenuTarget::All,
        bounds.left_bottom(),
        &context,
    );
    assert!(workspace.take_context_menu().is_some());
    assert_eq!(workspace.windows_menu_trigger(), Some(bounds));
    workspace.answer_context_menu(None, &context);
    workspace.open_context_menu(workspace.background_menu(), bounds.center());
    assert!(workspace.take_context_menu().is_some());
    assert_eq!(workspace.windows_menu_trigger(), None);
}

#[test]
fn an_attached_native_path_dialog_hides_the_client_window_and_preserves_cancel() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"first.txt");
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_open_path_attached(true);
    workspace.set_native_context_menus(true);
    workspace.open_context_menu(vec![MenuEntry::Separator], egui::Pos2::ZERO);
    assert!(workspace.context_menu.is_some());

    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert_eq!(
        workspace.native_open_path_draft(),
        Some(fixture.path.as_os_str())
    );
    assert!(!workspace.toolbar_state().can_open);
    assert!(workspace.context_menu.is_none());
    assert!(workspace.hold_window_close());
    assert!(!frame(&mut workspace).contains("Open by path"));

    workspace.answer_native_open_path("C:\\New Folder\\Next.zip".into(), false, &context);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        fixture.path
    );
    assert!(workspace.current.is_none());
    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert_eq!(
        workspace.native_open_path_draft(),
        Some(OsStr::new("C:\\New Folder\\Next.zip"))
    );
}

#[test]
fn the_native_path_presenter_cancels_then_opens_the_retained_unicode_draft() {
    fn present(request: OpenPathRequest, _parent: AlertParent) -> OpenPathFuture {
        let first = Path::new(&request.draft).file_name() != Some(OsStr::new("Nový archiv.zip"));
        Box::pin(std::future::ready(Ok(Some(OpenPathAnswer {
            draft: PathBuf::from(request.draft)
                .with_file_name("Nový archiv.zip")
                .into_os_string(),
            accepted: !first,
        }))))
    }

    let context = egui::Context::default();
    let fixture = Fixture::new(b"first.txt");
    let mut workspace = opened_workspace(&fixture, &context);
    let next = fixture.directory.join("Nový archiv.zip");
    fs::copy(&fixture.path, &next).unwrap();
    workspace.set_open_path_presenter(present);

    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert!(!workspace.toolbar_state().can_open);
    assert!(workspace.modal_archive_alert_pending());
    assert!(workspace.hold_window_close());
    assert!(!frame(&mut workspace).contains("Open by path"));
    workspace.service_open_path_dialog(AlertParent::default(), &context);
    assert_eq!(workspace.path_input, next.as_os_str());
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        fixture.path
    );

    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    workspace.service_open_path_dialog(AlertParent::default(), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.document.as_ref().unwrap().snapshot.path(), next);
}

#[test]
fn a_missing_native_path_presenter_falls_back_for_only_that_request() {
    fn missing(_request: OpenPathRequest, _parent: AlertParent) -> OpenPathFuture {
        Box::pin(std::future::ready(Ok(None)))
    }

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_open_path_presenter(missing);
    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    workspace.service_open_path_dialog(AlertParent::default(), &context);

    assert!(workspace.show_open_path);
    assert!(workspace.native_open_path_draft().is_none());
    assert!(frame(&mut workspace).contains("Open by path"));

    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert!(workspace.native_open_path_draft().is_some());
}

#[cfg(windows)]
#[test]
fn native_path_cancel_can_keep_unpaired_windows_code_units() {
    use std::os::windows::ffi::OsStringExt;

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_open_path_attached(true);
    let mut draft: Vec<u16> = "C:\\New Folder\\".encode_utf16().collect();
    draft.push(0xd800);
    draft.extend(".zip".encode_utf16());
    let draft = OsString::from_wide(&draft);

    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    workspace.answer_native_open_path(draft.clone(), false, &context);
    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert_eq!(workspace.native_open_path_draft(), Some(draft.as_os_str()));
    assert!(workspace.current.is_none());
}

#[test]
fn native_open_path_keeps_the_draft_on_cancel_and_opens_it_on_accept() {
    let first = Fixture::new(b"first.txt");
    let second = Fixture::new(b"second.txt");
    let spaced = second.directory.join("second archive.zip");
    fs::rename(&second.path, &spaced).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&first, &context);
    workspace.set_native_toolbar_attached(true);

    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert_eq!(
        workspace.native_open_path_draft(),
        Some(first.path.as_os_str())
    );
    workspace.dispatch_command(WorkspaceCommand::OpenArchive, &context);
    assert!(!workspace.native_picker_pending());
    assert!(workspace.native_open_path_draft().is_some());

    let draft = spaced.to_str().unwrap();
    workspace.answer_native_open_path(draft.into(), false, &context);
    assert!(workspace.native_open_path_draft().is_none());
    assert!(workspace.current.is_none());
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        first.path
    );

    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert_eq!(workspace.native_open_path_draft(), Some(OsStr::new(draft)));
    workspace.answer_native_open_path(draft.into(), true, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.document.as_ref().unwrap().snapshot.path(), spaced);
    assert!(workspace.native_open_path_draft().is_none());
}

#[test]
fn settings_actions_gate_filename_review_and_request_native_reset_confirmation() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let choice = FilenameChoice {
        encoding: Some(FilenameEncoding::Cp850),
        recovery: true,
        representation: None,
    };
    workspace.dispatch_command(
        WorkspaceCommand::ReviewSettingsFilenameFallback {
            generation: workspace.generation,
            choice,
        },
        &context,
    );
    assert!(
        !workspace.filename_review.open,
        "there is no archive to reinterpret"
    );
    assert!(workspace.worker.is_none());

    let fixture = Fixture::new(b"entry.txt");
    workspace.document = Some(fixture.document());
    workspace.generation = 1;
    workspace.dispatch_command(
        WorkspaceCommand::ReviewSettingsFilenameFallback {
            generation: 0,
            choice,
        },
        &context,
    );
    assert!(
        !workspace.filename_review.open,
        "discard the previous archive's draft"
    );

    workspace.dispatch_command(
        WorkspaceCommand::ReviewSettingsFilenameFallback {
            generation: 1,
            choice,
        },
        &context,
    );
    assert!(workspace.filename_review.open);
    assert_eq!(workspace.filename_review.choice, choice);
    workspace.cancel_filename_review();
    finish_job(&mut workspace);

    workspace.request_open_archive();
    workspace.dispatch_command(WorkspaceCommand::ResetWorkspaceSettings, &context);
    assert!(
        workspace.reset_settings_dialog.is_none(),
        "wait for the native open panel"
    );
    workspace.native_picker_request = None;
    workspace.dispatch_command(WorkspaceCommand::ResetWorkspaceSettings, &context);
    assert!(
        workspace.reset_settings_dialog.is_some(),
        "reset requires confirmation"
    );
}

#[test]
fn stale_open_cannot_replace_a_newer_document_or_reopen_a_closed_one() {
    let first = Fixture::new(b"first.txt");
    let second = Fixture::new(b"second.txt");
    let first_document = first.document();
    let second_document = second.document();
    let old = Ticket {
        generation: 1,
        request: 1,
    };
    let current = Ticket {
        generation: 2,
        request: 1,
    };
    let mut workspace = ArchiveWorkspace {
        generation: 2,
        request: 1,
        current: Some(current),
        blocks_selection: true,
        ..Default::default()
    };
    workspace.apply(document_reply(old, first_document));
    assert!(workspace.document.is_none());
    assert_eq!(workspace.current, Some(current));
    workspace.apply(document_reply(current, second_document.clone()));
    assert_eq!(
        workspace
            .document
            .as_ref()
            .expect("current document")
            .snapshot
            .id,
        second_document.snapshot.id
    );
    workspace.close(&egui::Context::default());
    workspace.apply(document_reply(current, second_document));
    assert!(workspace.document.is_none());
    assert!(workspace.current.is_none());
    assert!(workspace.rows.is_empty());
}

#[test]
fn the_preview_window_offers_to_prepare_an_unknown_size_entry() {
    use std::io::Write;

    let fixture = Fixture::new(b"unused.txt");
    let path = fixture.directory.join("notes.gz");
    let content = b"the pages of this stream\n".repeat(8192);
    let mut encoder = flate2::write::GzEncoder::new(
        fs::File::create(&path).unwrap(),
        flate2::Compression::fast(),
    );
    encoder.write_all(&content).unwrap();
    encoder.finish().unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path, &context);
    finish_job(&mut workspace);
    workspace.show_inspector = false;
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    workspace.open_preview_window(&context);
    assert!(
        workspace.current.is_none(),
        "opening the window did not prepare a copy"
    );

    let (worker, requests, _replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let (button, _) = painted_text_rect(&output, "Prepare Paged Preview")
        .expect("an explicit action for the unknown-length file");
    click_workspace(
        &context,
        &mut workspace,
        size,
        button.center(),
        egui::PointerButton::Primary,
        3,
    );
    let first = requests
        .try_recv()
        .expect("the explicit preparation starts");
    workspace.apply(Reply {
        ticket: first.ticket,
        result: Err(ArchiveError::MemoryNeeded {
            needed: 2 << 30,
            limit: arcforge_core::archive::MemoryLimit::Available { bytes: 1 << 30 },
        }),
    });
    assert!(workspace.memory_prompt_on_screen());
    workspace.service_native_picker(&NoNativeParent, &context);
    workspace.service_native_picker(&NoNativeParent, &context);
    let request = requests
        .try_recv()
        .expect("Continue retries the same preparation");
    assert!(matches!(
        request.task,
        Task::PreviewPage {
            source: None,
            offset: 0,
            ..
        }
    ));
    let report: jobs::ReportProgress = Arc::new(|_| {});
    let completed = jobs::execute(&request, &report).expect("prepare a verified spool");
    let Completed::PreviewPage(page) = &completed else {
        panic!("expected a prepared preview page");
    };
    let canceled_copy = Arc::downgrade(&page.source);
    assert!(workspace.cancel_preview_request());
    let document = workspace.document.clone().expect("open gzip document");
    workspace.load_range_page(document, 0, None, 0, &context);
    let retry = requests.try_recv().expect("retry preparation");
    workspace.apply(Reply {
        ticket: request.ticket,
        result: Ok(completed),
    });
    assert!(
        workspace.range_preview.is_none(),
        "a canceled page was shown"
    );
    assert!(
        canceled_copy.upgrade().is_none(),
        "the canceled spool lease survived"
    );
    assert_eq!(workspace.current, Some(retry.ticket));
    workspace.apply(Reply {
        ticket: retry.ticket,
        result: jobs::execute(&retry, &report),
    });
    let page = workspace.range_preview.as_ref().expect("prepared Hex page");
    assert_eq!(page.source.size(), content.len() as u64);
    assert_eq!(
        page.source.integrity(),
        arcforge_core::archive::PreviewRangeIntegrity::Verified
    );
    assert_eq!(
        page.content.window.bytes,
        content[..arcforge_core::archive::PREVIEW_WINDOW_BYTES]
    );
    assert_eq!(page.content.text.as_bytes(), page.content.window.bytes);
    assert!(!page.content.text_lossy);
    let verified_copy = Arc::downgrade(&page.source);
    workspace.close_preview_window();
    assert!(workspace.range_preview.is_none());
    assert!(verified_copy.upgrade().is_none());

    workspace.open_preview_window(&context);
    let document = workspace.document.clone().expect("open gzip document");
    workspace.load_range_page(document, 0, None, 0, &context);
    let closing = requests
        .try_recv()
        .expect("preparation in the reopened window");
    let completed = jobs::execute(&closing, &report).expect("a queued result just before close");
    let Completed::PreviewPage(page) = &completed else {
        panic!("expected a prepared preview page");
    };
    let closed_copy = Arc::downgrade(&page.source);
    workspace.close_preview_window();
    workspace.apply(Reply {
        ticket: closing.ticket,
        result: Ok(completed),
    });
    assert!(workspace.preview_window.is_none());
    assert!(workspace.range_preview.is_none());
    assert!(
        closed_copy.upgrade().is_none(),
        "the closed viewer retained its queued result"
    );
}

#[test]
fn a_paged_preview_can_retry_while_its_canceled_read_is_stalled() {
    use std::io::Write as _;

    use arcforge_core::archive::{
        CreateOptions, InputLimits, StreamLimits, create_archive, plan_new_archive_inputs,
    };

    let fixture = Fixture::new(b"unused.txt");
    let input = fixture.directory.join("notes.txt");
    let path = fixture.directory.join("notes.zip");
    let content = b"notes for the next preview\n".repeat(8192);
    let mut file = fs::File::create(&input).unwrap();
    file.write_all(&content).unwrap();
    file.set_len(jobs::EXTENDED_PREVIEW_BYTES + 1).unwrap();
    drop(file);
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(&[input], &InputLimits::default(), &cancel).unwrap();
    create_archive(
        &inputs,
        &path,
        &CreateOptions::default(),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    retry_stalled_paged_preview(path, &content);
}

#[test]
fn a_gzip_preview_can_retry_while_its_canceled_read_is_stalled() {
    use std::io::Write as _;

    let fixture = Fixture::new(b"unused.txt");
    let path = fixture.directory.join("notes.txt.gz");
    let content = b"notes for the next preview\n".repeat(8192);
    let mut encoder = flate2::write::GzEncoder::new(
        fs::File::create(&path).unwrap(),
        flate2::Compression::fast(),
    );
    encoder.write_all(&content).unwrap();
    encoder.finish().unwrap();
    retry_stalled_paged_preview(path, &content);
}

fn retry_stalled_paged_preview(path: PathBuf, content: &[u8]) {
    use std::time::{Duration, Instant};

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path, &context);
    finish_job(&mut workspace);
    workspace.show_inspector = false;
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    workspace.open_preview_window(&context);
    let document = workspace.document.clone().expect("open preview document");
    assert!(
        arcforge_core::archive::open_entry_preview_range(
            &document.source,
            0,
            &Default::default(),
            &CancellationToken::new(),
        )
        .unwrap()
        .is_none()
    );

    let wait_held = |hold: &jobs::open_hold::Hold| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while hold.held().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        hold.held().is_some()
    };
    let first = jobs::open_hold::arm_first(document.source.path());
    workspace.load_range_page(Arc::clone(&document), 0, None, 0, &context);
    if !wait_held(&first) {
        first.release();
        panic!("the first preview never reached its checkpoint");
    }
    assert!(workspace.stop_preview_read());

    let second = jobs::open_hold::arm_first(document.source.path());
    workspace.load_range_page(Arc::clone(&document), 0, None, 0, &context);
    if !wait_held(&second) {
        first.release();
        second.release();
        panic!("the retry waited for the canceled preview to return");
    }
    assert!(workspace.stop_preview_read());
    workspace.load_range_page(Arc::clone(&document), 0, None, 0, &context);
    assert!(workspace.worker.as_ref().unwrap().preview_waits());
    assert!(workspace.stop_preview_read());
    let page_size = arcforge_core::archive::PREVIEW_WINDOW_BYTES;
    let latest = jobs::open_hold::arm_first(document.source.path());
    workspace.load_range_page(document, 0, None, page_size as u64, &context);
    assert!(workspace.worker.as_ref().unwrap().preview_waits());

    // Free one slot. The most recent request can use it even while the
    // first canceled worker is still at its checkpoint.
    second.release();
    let deadline = Instant::now() + Duration::from_secs(5);
    while latest.held().is_none() && Instant::now() < deadline {
        workspace.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    let started = latest.held().is_some();
    latest.release();
    if !started {
        first.release();
        panic!("the latest preview did not start when one slot opened");
    }
    // The slot deadline measures scheduling. Verifying a page of the
    // 64 MiB deflated file requires reading the whole entry in a debug
    // build. Keep the first worker held until that work finishes too.
    finish_job(&mut workspace);
    first.release();
    let page = workspace
        .range_preview
        .as_ref()
        .expect("retry produced a page");
    assert_eq!(
        page.source.integrity(),
        arcforge_core::archive::PreviewRangeIntegrity::Verified
    );
    assert_eq!(page.content.window.offset, page_size as u64);
    assert_eq!(page.content.window.bytes, content[page_size..2 * page_size]);
}

#[cfg(target_os = "macos")]
#[test]
fn a_large_pdf_keeps_the_same_window_and_verified_file_when_switching_to_hex() {
    use std::io::Write as _;

    let fixture = Fixture::new(b"archive.pdf");
    let mut payload = b"%PDF-1.4\n".to_vec();
    payload.resize(jobs::EXTENDED_PREVIEW_BYTES as usize, b' ');
    let stream = b"0 g 0 0 72 72 re f\n";
    let content = format!(
        "<< /Length {} >>\nstream\n{}endstream",
        stream.len(),
        std::str::from_utf8(stream).unwrap()
    );
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 72 72] /Contents 4 0 R >>",
        content.as_str(),
    ];
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(payload.len());
        writeln!(&mut payload, "{} 0 obj\n{object}\nendobj", index + 1).unwrap();
    }
    let xref = payload.len();
    writeln!(&mut payload, "xref\n0 5\n0000000000 65535 f ").unwrap();
    for offset in offsets {
        writeln!(&mut payload, "{offset:010} 00000 n ").unwrap();
    }
    writeln!(
        &mut payload,
        "trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
    )
    .unwrap();
    fs::write(&fixture.path, stored_zip(b"archive.pdf", &payload)).unwrap();

    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_inspector = false;
    workspace.native_toolbar_attached = true;
    let shown = std::rc::Rc::new(std::cell::RefCell::new(None));
    let native_surface = std::rc::Rc::clone(&shown);
    let releases = std::rc::Rc::new(std::cell::Cell::new(0));
    let released = std::rc::Rc::clone(&releases);
    workspace.set_embedded_quick_look(
        |_, _| true,
        move |request| {
            let file = match request {
                EmbeddedQuickLookRequest::Show { file, .. } => Some(Arc::clone(file)),
                EmbeddedQuickLookRequest::Hide => None,
                EmbeddedQuickLookRequest::Release => {
                    released.set(released.get() + 1);
                    None
                }
            };
            let visible = file.is_some();
            *native_surface.borrow_mut() = file;
            visible
        },
    );
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    workspace.open_preview_window(&context);
    finish_job(&mut workspace);
    assert!(
        workspace.preview.is_none(),
        "starting with the original byte page is cheap"
    );
    configure_style(&context);
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    assert_eq!(
        workspace.native_pdf_preview_control(),
        Some(true),
        "a large PDF should offer the system renderer"
    );
    let real_worker = workspace.worker.take();
    let (worker, requests, _replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    workspace.open_pdf_in_quick_look(&context);
    native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    assert_eq!(workspace.native_pdf_preview_control(), Some(false));
    let canceled = requests
        .try_recv()
        .expect("Quick Look starts explicit preparation");
    assert!(matches!(canceled.task, Task::PreviewSystemPdf { .. }));
    assert!(workspace.stop_preview_read());
    assert!(canceled.cancel.is_cancelled());
    workspace.apply(Reply {
        ticket: canceled.ticket,
        result: Err(ArchiveError::SourceChanged),
    });
    assert!(workspace.native_quick_look().is_none());
    assert!(workspace.range_preview.is_some());

    workspace.worker = real_worker;
    workspace.open_pdf_in_quick_look(&context);
    finish_job(&mut workspace);
    let window = workspace.preview_window;
    let document = workspace.document.as_ref().unwrap().clone();
    let paint = |workspace: &mut ArchiveWorkspace| {
        context
            .run_ui(Default::default(), |ui| {
                workspace.show_range_preview(ui, &document, 0)
            })
            .textures_delta
            .clear();
    };
    context.set_embed_viewports(false);
    paint(&mut workspace);
    let file = shown
        .borrow()
        .as_ref()
        .expect("PDF inside the preview")
        .clone();
    let path = file.path().to_owned();
    assert_eq!(path.file_name().unwrap(), "Preview.pdf");
    assert!(path.metadata().unwrap().permissions().readonly());
    assert_eq!(fs::read(&path).unwrap(), payload);
    assert!(workspace.native_quick_look().is_none());

    // A verified document does not guarantee that Quick Look painted a page.
    // An explicit retry should replace only the stuck native surface.
    let prepared = workspace.request;
    assert!(workspace.showing_prepared_pdf());
    let before = releases.get();
    workspace.open_pdf_in_quick_look(&context);
    assert!(
        shown.borrow().is_none(),
        "the old renderer is still attached"
    );
    assert_eq!(releases.get(), before + 1);
    assert_eq!(workspace.request, prepared);
    paint(&mut workspace);
    assert!(Arc::ptr_eq(shown.borrow().as_ref().unwrap(), &file));
    assert_eq!(workspace.preview_window, window);

    workspace.preview_show_image = false;
    workspace.preview_hex = true;
    paint(&mut workspace);
    assert!(shown.borrow().is_none(), "Hex has the full content area");
    assert!(!workspace.showing_prepared_pdf());
    assert_eq!(workspace.preview_window, window);

    let page = workspace.range_preview.as_ref().unwrap();
    let source = Some(Arc::clone(&page.source));
    let offset = arcforge_core::archive::PREVIEW_WINDOW_BYTES;
    workspace.load_range_page(Arc::clone(&document), 0, source, offset as u64, &context);
    finish_job(&mut workspace);
    let page = workspace.range_preview.as_ref().unwrap();
    assert_eq!(page.content.window.bytes, payload[offset..offset * 2]);

    let request = workspace.request;
    workspace.open_pdf_in_quick_look(&context);
    assert_eq!(
        workspace.request, request,
        "switching back should reuse the verified file"
    );
    paint(&mut workspace);
    assert_eq!(releases.get(), before + 1);
    assert!(
        shown
            .borrow()
            .as_ref()
            .is_some_and(|shown| Arc::ptr_eq(shown, &file))
    );
    assert_eq!(workspace.preview_window, window);
    workspace.close_preview_window();
    assert!(workspace.preview_window.is_none());
    assert!(workspace.range_preview.is_none());
    assert!(shown.borrow().is_none());
    assert!(
        path.exists(),
        "an outstanding native lease keeps the file alive"
    );
    drop(file);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while path.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "the preview lease did not release its file"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn the_preview_window_renders_a_jpeg_above_the_whole_entry_budget() {
    let name = b"large.jpg";
    let fixture = Fixture::new(name);
    let mut encoded = Vec::new();
    let pixels = image::RgbImage::from_pixel(2400, 1600, image::Rgb([30, 120, 210]));
    image::codecs::jpeg::JpegEncoder::new(&mut encoded)
        .encode_image(&pixels)
        .unwrap();
    // A JPEG comment is skipped by the decoder. Repeated legal comments
    // separate a large original file from a large decoded pixel buffer.
    const COMMENT_DATA: usize = 65_533;
    let whole_entry_limit = jobs::EXTENDED_PREVIEW_BYTES as usize;
    let mut payload = Vec::with_capacity(whole_entry_limit + 2 * COMMENT_DATA);
    payload.extend_from_slice(&encoded[..2]);
    while payload.len() + encoded.len() - 2 <= whole_entry_limit {
        payload.extend_from_slice(&[0xff, 0xfe, 0xff, 0xff]);
        payload.resize(payload.len() + COMMENT_DATA, b' ');
    }
    payload.extend_from_slice(&encoded[2..]);
    fs::write(&fixture.path, stored_zip(name, &payload)).unwrap();

    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    // The test context embeds the detached window in the workspace.
    // Hide the Inspector so a painted Hex label identifies the preview tab.
    workspace.show_inspector = false;
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    assert!(
        workspace.current.is_none(),
        "selection keeps the automatic budget"
    );
    #[cfg(target_os = "macos")]
    {
        workspace.show_inspector = true;
        workspace.set_native_toolbar_attached(true);
        workspace.set_native_inspector_in_titlebar(false);
        let frame = native_workspace_frame(
            &context,
            &mut workspace,
            egui::vec2(1092.0, 666.0),
            0,
            vec![],
        );
        assert!(painted_text_rect(&frame, "Open Paged Preview").is_some());
        assert!(painted_text_rect(&frame, "4 KiB per page · Checksum unchecked").is_some());
        assert!(workspace.current.is_none());
        workspace.show_inspector = false;
        workspace.set_native_toolbar_attached(false);
    }
    workspace.open_preview_window(&context);
    finish_job(&mut workspace);
    assert!(workspace.preview.is_none(), "no whole payload was loaded");
    configure_style(&context);
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let (tab, _) = painted_text_rect(&output, "Image")
        .expect("the detached viewer offers the image above its whole-entry byte limit");
    let page = workspace.range_preview.as_ref().unwrap();
    let page_bytes = arcforge_core::archive::PREVIEW_WINDOW_BYTES;
    assert_eq!(page.content.window.bytes, payload[..page_bytes]);
    assert!(
        page.image.is_none(),
        "Hex is available before decoding the image"
    );

    let real_worker = workspace.worker.take();
    let (worker, requests, _replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    click_workspace(
        &context,
        &mut workspace,
        size,
        tab.center(),
        egui::PointerButton::Primary,
        3,
    );
    let request = requests
        .try_recv()
        .expect("the Image tab starts a separate job");
    assert!(matches!(request.task, Task::PreviewImage { .. }));
    assert!(workspace.stop_preview_read());
    assert!(request.cancel.is_cancelled());
    workspace.apply(Reply {
        ticket: request.ticket,
        result: Err(ArchiveError::SourceChanged),
    });
    assert!(!workspace.source_changed);
    let page = workspace.range_preview.as_ref().unwrap();
    assert_eq!(page.content.window.bytes, payload[..page_bytes]);
    assert!(page.image.is_none());

    workspace.worker = real_worker;
    let output = native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
    #[cfg(target_os = "macos")]
    let (button, _) = {
        assert!(workspace.preview_hex && !workspace.preview_show_image);
        assert!(painted_text_rect(&output, "Copy Page").is_some());
        assert!(painted_text_rect(&output, "Partial preview · Checksum unchecked").is_some());
        assert!(painted_text_rect(&output, "Load Image").is_none());
        assert!(workspace.current.is_none());
        painted_text_rect(&output, "Image").unwrap()
    };
    #[cfg(not(target_os = "macos"))]
    let (button, _) = painted_text_rect(&output, "Load Image").unwrap();
    click_workspace(
        &context,
        &mut workspace,
        size,
        button.center(),
        egui::PointerButton::Primary,
        7,
    );
    finish_job(&mut workspace);
    let page = workspace.range_preview.as_ref().unwrap();
    let image = page.image.clone().unwrap().expect("JPEG decodes").image;
    assert_eq!(image.resolution(), [2048, 1365]);
    let sample = image.pixels()[image.pixels().len() / 2];
    assert!(sample.r().abs_diff(30) < 4);
    assert!(sample.g().abs_diff(120) < 4);
    assert!(sample.b().abs_diff(210) < 4);
    assert_eq!(
        page.source.integrity(),
        arcforge_core::archive::PreviewRangeIntegrity::Partial
    );

    let output = native_workspace_frame(&context, &mut workspace, size, 10, vec![]);
    assert!(workspace.preview_texture.is_some());
    let (hex_tab, _) = painted_text_rect(&output, "Hex").unwrap();
    click_workspace(
        &context,
        &mut workspace,
        size,
        hex_tab.center(),
        egui::PointerButton::Primary,
        11,
    );
    assert!(workspace.preview_hex && !workspace.preview_show_image);
    let output = native_workspace_frame(&context, &mut workspace, size, 14, vec![]);
    let (next_button, _) = painted_text_rect(&output, "Next").unwrap();
    click_workspace(
        &context,
        &mut workspace,
        size,
        next_button.center(),
        egui::PointerButton::Primary,
        15,
    );
    finish_job(&mut workspace);
    let page = workspace.range_preview.as_ref().unwrap();
    assert_eq!(page.content.window.offset, page_bytes as u64);
    assert_eq!(
        page.content.window.bytes,
        payload[page_bytes..2 * page_bytes]
    );
    assert!(Arc::ptr_eq(
        &page.image.as_ref().unwrap().as_ref().unwrap().image,
        &image
    ));
    workspace.close_preview_window();
    assert!(
        workspace.preview_texture.is_none(),
        "closing the window releases its texture"
    );
}

#[test]
fn the_preview_window_renders_a_jpeg_from_a_verified_spool() {
    use std::io::Write;

    let fixture = Fixture::new(b"unused.txt");
    let path = fixture.directory.join("photo.jpg.gz");
    let mut encoded = Vec::new();
    let pixels = image::RgbImage::from_pixel(3, 2, image::Rgb([30, 120, 210]));
    image::codecs::jpeg::JpegEncoder::new(&mut encoded)
        .encode_image(&pixels)
        .unwrap();
    let mut encoder = flate2::write::GzEncoder::new(
        fs::File::create(&path).unwrap(),
        flate2::Compression::fast(),
    );
    encoder.write_all(&encoded).unwrap();
    encoder.finish().unwrap();

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path, &context);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    workspace.open_preview_window(&context);
    let document = workspace.document.clone().unwrap();
    workspace.load_range_page(document.clone(), 0, None, 0, &context);
    finish_job(&mut workspace);
    let page = workspace.range_preview.as_ref().unwrap();
    let source = Arc::clone(&page.source);
    let raster = page.raster.expect("JPEG recognized");
    assert_eq!(raster, uturis_picture::Format::Jpeg);
    assert!(page.image.is_none());
    assert_eq!(page.content.window.bytes, encoded);
    workspace.submit_preview_read(
        Task::PreviewImage {
            document,
            source,
            raster,
        },
        0,
        super::PreviewOrigin::Window,
        &context,
    );
    finish_job(&mut workspace);
    let page = workspace.range_preview.as_ref().unwrap();
    let image = page
        .image
        .as_ref()
        .unwrap()
        .as_ref()
        .expect("spooled JPEG decodes");
    assert_eq!(image.image.resolution(), [3, 2]);
    assert_eq!(image.note, None);
    assert_eq!(
        page.source.integrity(),
        arcforge_core::archive::PreviewRangeIntegrity::Verified
    );
    assert_eq!(page.content.window.bytes, encoded);
}

const RANGED_RASTER_PIXELS: [u8; 18] = [
    230, 20, 10, 230, 20, 10, 230, 20, 10, 10, 20, 230, 10, 20, 230, 10, 20, 230,
];

fn check_large_ranged_raster(name: &[u8], payload: &[u8]) {
    assert!(payload.len() as u64 > jobs::EXTENDED_PREVIEW_BYTES);
    let fixture = Fixture::new(name);
    fs::write(&fixture.path, stored_zip(name, payload)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    assert!(workspace.current.is_none());
    workspace.open_preview_window(&context);
    finish_job(&mut workspace);
    let page_bytes = arcforge_core::archive::PREVIEW_WINDOW_BYTES;
    let page = workspace.range_preview.as_ref().unwrap();
    assert_eq!(&page.content.window.bytes, &payload[..page_bytes]);
    assert!(
        page.image.is_none(),
        "the original bytes are available first"
    );

    configure_style(&context);
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let (tab, _) =
        painted_text_rect(&output, "Image").expect("the raster has a range-backed Image tab");
    click_workspace(
        &context,
        &mut workspace,
        size,
        tab.center(),
        egui::PointerButton::Primary,
        3,
    );
    finish_job(&mut workspace);
    assert!(workspace.preview.is_none(), "no whole payload was loaded");
    let page = workspace.range_preview.as_ref().unwrap();
    assert_eq!(
        page.source.integrity(),
        arcforge_core::archive::PreviewRangeIntegrity::Partial
    );
    let image = &page
        .image
        .as_ref()
        .unwrap()
        .as_ref()
        .expect("raster decodes")
        .image;
    assert_eq!(
        image.resolution(),
        [2, 3],
        "EXIF orientation rotates the 3 × 2 raster"
    );
    assert_eq!(image.pixels()[0], egui::Color32::from_rgb(10, 20, 230));
    assert_eq!(image.pixels()[1], egui::Color32::from_rgb(230, 20, 10));
    assert_eq!(&page.content.window.bytes, &payload[..page_bytes]);
}

#[test]
fn the_preview_window_renders_a_large_png_without_collecting_its_chunks() {
    // Little-endian EXIF IFD with a single Orientation value of 6.
    let exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let mut info = png::Info::with_size(3, 2);
    info.color_type = png::ColorType::Rgb;
    info.exif_metadata = Some(std::borrow::Cow::Borrowed(exif));
    let mut payload = Vec::new();
    let mut png = png::Encoder::with_info(&mut payload, info)
        .unwrap()
        .write_header()
        .unwrap();
    let comment = [0; 64 * 1024];
    for _ in 0..=jobs::EXTENDED_PREVIEW_BYTES as usize / comment.len() {
        png.write_chunk(png::chunk::ChunkType(*b"vpAg"), &comment)
            .unwrap();
    }
    png.write_image_data(&RANGED_RASTER_PIXELS).unwrap();
    png.finish().unwrap();
    check_large_ranged_raster(b"photo.png", &payload);
}

#[test]
fn the_preview_window_seeks_to_the_strip_of_a_large_tiff() {
    let strip = jobs::EXTENDED_PREVIEW_BYTES as u32 + 1;
    let bits = 8 + 2 + 11 * 12 + 4;
    let mut payload = b"II*\0\x08\0\0\0".to_vec();
    let tags: [(u16, u16, u32, u32); 11] = [
        (256, 4, 1, 3),     // ImageWidth
        (257, 4, 1, 2),     // ImageLength
        (258, 3, 3, bits),  // BitsPerSample
        (259, 3, 1, 1),     // Compression
        (262, 3, 1, 2),     // PhotometricInterpretation
        (273, 4, 1, strip), // StripOffsets
        (274, 3, 1, 6),     // Orientation
        (277, 3, 1, 3),     // SamplesPerPixel
        (278, 4, 1, 2),     // RowsPerStrip
        (279, 4, 1, 18),    // StripByteCounts
        (284, 3, 1, 1),     // PlanarConfiguration
    ];
    payload.extend_from_slice(&(tags.len() as u16).to_le_bytes());
    for (tag, kind, count, value) in tags {
        payload.extend_from_slice(&tag.to_le_bytes());
        payload.extend_from_slice(&kind.to_le_bytes());
        payload.extend_from_slice(&count.to_le_bytes());
        payload.extend_from_slice(&value.to_le_bytes());
    }
    payload.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(payload.len(), bits as usize);
    payload.extend_from_slice(&[8, 0, 8, 0, 8, 0]);
    payload.resize(strip as usize, 0);
    payload.extend_from_slice(&RANGED_RASTER_PIXELS);
    check_large_ranged_raster(b"photo.tiff", &payload);
}

#[test]
fn the_preview_window_reads_a_large_stored_zip_entry_in_original_byte_pages() {
    let fixture = Fixture::new(b"large.bin");
    let mut payload = vec![b'a'; jobs::EXTENDED_PREVIEW_BYTES as usize + 1];
    let page_bytes = arcforge_core::archive::PREVIEW_WINDOW_BYTES;
    let boundary = page_bytes - 1;
    let wide = "🦀";
    payload[boundary..boundary + wide.len()].copy_from_slice(wide.as_bytes());
    payload[jobs::EXTENDED_PREVIEW_BYTES as usize] = b'z';
    fs::write(&fixture.path, stored_zip(b"large.bin", &payload)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    // The test context embeds the detached window in the workspace.
    // Hide the Inspector so a painted Hex label identifies the preview tab.
    workspace.show_inspector = false;
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    assert!(
        workspace.current.is_none(),
        "selection keeps the automatic budget"
    );
    workspace.open_preview_window(&context);
    assert!(
        workspace.current.is_some(),
        "the large Stored entry starts a page read"
    );
    finish_job(&mut workspace);
    let page = workspace.range_preview.as_ref().expect("first byte page");
    assert_eq!(page.content.window.offset, 0);
    assert_eq!(page.content.window.bytes, payload[..page_bytes]);
    assert!(workspace.preview.is_none(), "no whole payload was loaded");

    configure_style(&context);
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let (text_tab, _) =
        painted_text_rect(&output, "Text (UTF-8)").expect("a paged UTF-8 view is available");
    click_workspace(
        &context,
        &mut workspace,
        size,
        text_tab.center(),
        egui::PointerButton::Primary,
        3,
    );
    workspace.dispatch_command(WorkspaceCommand::SelectAllPreview, &context);
    workspace.dispatch_command(WorkspaceCommand::CopyPreview, &context);
    let output = native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
    let expected = format!("{}{wide}", "a".repeat(boundary));
    assert!(
        output
            .platform_output
            .commands
            .contains(&egui::OutputCommand::CopyText(expected)),
        "the first page owns the character starting before its byte boundary"
    );
    let (next_button, _) = painted_text_rect(&output, "Next").unwrap();
    click_workspace(
        &context,
        &mut workspace,
        size,
        next_button.center(),
        egui::PointerButton::Primary,
        7,
    );
    finish_job(&mut workspace);
    let page = workspace.range_preview.as_ref().unwrap();
    assert_eq!(page.content.window.offset, page_bytes as u64);
    assert_eq!(
        page.content.window.bytes,
        payload[page_bytes..2 * page_bytes]
    );
    workspace.dispatch_command(WorkspaceCommand::SelectAllPreview, &context);
    workspace.dispatch_command(WorkspaceCommand::CopyPreview, &context);
    let output = native_workspace_frame(&context, &mut workspace, size, 10, vec![]);
    let expected = "a".repeat(page_bytes - (wide.len() - 1));
    assert!(
        output
            .platform_output
            .commands
            .contains(&egui::OutputCommand::CopyText(expected)),
        "continuation bytes from the previous page are skipped in the text view"
    );
    let (previous_button, _) = painted_text_rect(&output, "Previous").unwrap();
    click_workspace(
        &context,
        &mut workspace,
        size,
        previous_button.center(),
        egui::PointerButton::Primary,
        11,
    );
    finish_job(&mut workspace);
    let output = native_workspace_frame(&context, &mut workspace, size, 14, vec![]);
    let (hex_tab, _) = painted_text_rect(&output, "Hex").unwrap();
    click_workspace(
        &context,
        &mut workspace,
        size,
        hex_tab.center(),
        egui::PointerButton::Primary,
        15,
    );
    assert!(workspace.preview_hex && !workspace.preview_show_image);

    let page = workspace.range_preview.as_ref().unwrap();
    let source = Some(Arc::clone(&page.source));
    let document = workspace.document.clone().unwrap();
    let (worker, requests, _replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    workspace.load_range_page(
        document.clone(),
        0,
        source.clone(),
        jobs::EXTENDED_PREVIEW_BYTES,
        &context,
    );
    let canceled = requests.try_recv().unwrap();
    assert!(workspace.stop_preview_read());
    assert!(canceled.cancel.is_cancelled());
    workspace.apply(Reply {
        ticket: canceled.ticket,
        result: Err(ArchiveError::SourceChanged),
    });
    assert_eq!(
        workspace
            .range_preview
            .as_ref()
            .unwrap()
            .content
            .window
            .offset,
        0
    );
    assert!(!workspace.source_changed);

    workspace.load_range_page(document, 0, source, jobs::EXTENDED_PREVIEW_BYTES, &context);
    let request = requests.try_recv().unwrap();
    let report: jobs::ReportProgress = Arc::new(|_| {});
    workspace.apply(Reply {
        ticket: request.ticket,
        result: jobs::execute(&request, &report),
    });
    let page = workspace.range_preview.as_ref().unwrap();
    assert_eq!(page.content.window.offset, jobs::EXTENDED_PREVIEW_BYTES);
    assert_eq!(page.content.window.bytes, b"z");

    configure_style(&context);
    workspace.dispatch_command(WorkspaceCommand::SelectAllPreview, &context);
    workspace.dispatch_command(WorkspaceCommand::CopyPreview, &context);
    let output = native_workspace_frame(&context, &mut workspace, size, 18, vec![]);
    let mut expected = String::new();
    jobs::write_hex_row_at(&mut expected, jobs::EXTENDED_PREVIEW_BYTES, b"z");
    assert!(
        output
            .platform_output
            .commands
            .contains(&egui::OutputCommand::CopyText(expected))
    );

    workspace.close_preview_window();
    assert!(workspace.range_preview.is_none());
}

#[test]
fn closing_the_preview_window_stops_its_read_but_keeps_an_inspector_read() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    for owned_by_window in [false, true] {
        let mut workspace = opened_workspace(&fixture, &context);
        let (worker, requests, _replies) = Worker::test_channels();
        workspace.worker = Some(worker);
        workspace.selected = Some(0);
        workspace.selected_entries.insert(0);
        let window = Some((workspace.generation, 0));
        if owned_by_window {
            workspace.open_preview_window(&context);
        } else {
            workspace.preview_window = window;
            workspace.preview_requested(&context);
        }
        let request = requests.try_recv().expect("an explicit preview read");
        assert_eq!(workspace.preview_window, window);

        workspace.close_preview_window();

        assert!(workspace.preview_window.is_none());
        assert_eq!(request.cancel.is_cancelled(), owned_by_window);
        assert_eq!(
            workspace.current,
            (!owned_by_window).then_some(request.ticket),
        );
        workspace.apply(Reply {
            ticket: request.ticket,
            result: Ok(Completed::Preview(preview(0))),
        });
        assert_eq!(workspace.preview.is_none(), owned_by_window);
        if owned_by_window {
            assert_eq!(workspace.status, "Preview canceled.");
        }
    }
}

#[test]
fn stale_preview_and_cancelled_error_cannot_overwrite_current_selection() {
    let fixture = Fixture::new(b"entry.txt");
    let current = Ticket {
        generation: 3,
        request: 2,
    };
    let mut workspace = ArchiveWorkspace {
        document: Some(fixture.document()),
        selected: Some(0),
        generation: 3,
        request: 2,
        current: Some(current),
        ..Default::default()
    };
    workspace.apply(Reply {
        ticket: Ticket {
            generation: 3,
            request: 1,
        },
        result: Ok(Completed::Preview(preview(0))),
    });
    assert!(workspace.preview.is_none());
    assert_eq!(workspace.current, Some(current));
    workspace.apply(Reply {
        ticket: current,
        result: Ok(Completed::Preview(preview(1))),
    });
    assert!(
        workspace.preview.is_none(),
        "a matching ticket also needs the selected entry"
    );
    workspace.current = Some(Ticket {
        generation: 3,
        request: 3,
    });
    let cancelled = workspace.current.expect("pending request");
    workspace.cancel();
    workspace.apply(Reply {
        ticket: cancelled,
        result: Err(ArchiveError::SourceChanged),
    });
    assert!(!workspace.source_changed);
    assert!(workspace.error.is_none());
    assert_eq!(workspace.selected, Some(0));
}

#[test]
fn a_failed_filename_operation_says_what_is_unchanged_only_where_it_is() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    for (error, status) in [
        (
            ArchiveError::InvalidArchive("no such name".into()),
            "The filename operation did not complete. The archive is unchanged.",
        ),
        (
            ArchiveError::SourceChanged,
            "The filename operation did not complete.",
        ),
    ] {
        let mut workspace = opened_workspace(&fixture, &context);
        let ticket = Ticket {
            generation: workspace.generation,
            request: workspace.request,
        };
        workspace.current = Some(ticket);
        workspace.filename_review.preparing = true;
        workspace.apply(Reply {
            ticket,
            result: Err(error),
        });
        assert_eq!(workspace.status, status);
        assert!(workspace.error.is_some());
    }
}

#[test]
fn a_view_change_keeps_the_inspector_on_the_selected_entry() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Documents/Guide.txt", b"guide"),
            (b"README.txt", b"readme"),
            (b"Zipped notes.txt", b"notes"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::Outline, &context);
    finish_job(&mut workspace);
    let readme = workspace
        .rows
        .iter()
        .position(|row| {
            row.entry.is_some_and(|index| {
                workspace.document.as_ref().unwrap().snapshot.entries[index]
                    .name
                    .display
                    == "README.txt"
            })
        })
        .expect("README.txt row");
    workspace.select_row(readme, egui::Modifiers::NONE);
    workspace.preview_selected(&context);
    finish_job(&mut workspace);
    let subject = workspace.selected.expect("an Inspector subject");
    workspace.inspector_tab = 1;
    assert!(workspace.preview.is_some());

    for mode in [
        ViewMode::List,
        ViewMode::Outline,
        ViewMode::Icons,
        ViewMode::Columns,
    ] {
        workspace.set_view(mode, &context);
        finish_job(&mut workspace);
        assert_eq!(workspace.view_mode, mode);
        assert_eq!(
            workspace.selected_entries,
            BTreeSet::from([subject]),
            "{mode:?}"
        );
        assert_eq!(workspace.selected, Some(subject), "{mode:?}");
        assert!(workspace.preview.is_some(), "{mode:?}");
        assert_eq!(workspace.inspector_tab, 1, "{mode:?}");
    }

    // Icons on the Mac enters the folder of a selected descendant.
    // Leaving that folder then takes the row out of view.
    workspace.set_view(ViewMode::Outline, &context);
    finish_job(&mut workspace);
    workspace.toggle_folder("Documents/".into(), &context);
    finish_job(&mut workspace);
    let guide = workspace
        .rows
        .iter()
        .position(|row| row.depth == 1)
        .expect("Guide.txt inside the expanded folder");
    workspace.select_row(guide, egui::Modifiers::NONE);
    workspace.preview_selected(&context);
    finish_job(&mut workspace);
    assert!(workspace.selected.is_some());
    #[cfg(target_os = "macos")]
    let guide_id = workspace.selected.unwrap();
    workspace.set_view(ViewMode::Icons, &context);
    finish_job(&mut workspace);
    #[cfg(target_os = "macos")]
    {
        assert_eq!(workspace.folder.as_deref(), Some("Documents/"));
        assert_eq!(workspace.selected_entries, BTreeSet::from([guide_id]));
        assert_eq!(workspace.selected, Some(guide_id));
        assert_eq!(workspace.inspector_tab, 1);
        assert_eq!(
            workspace.preview.as_ref().unwrap().preview.entry_id,
            guide_id
        );
        workspace.dispatch_command(WorkspaceCommand::GoBack, &context);
        finish_job(&mut workspace);
        assert_eq!(workspace.folder, None);
    }
    assert_eq!(workspace.selection_count(), 0);
    assert_eq!(workspace.selected, None);
    assert!(workspace.preview.is_none());
}

/// Delete, Open and the other commands act on the selection, so an item
/// leaves it when its row does.
#[test]
fn an_item_leaves_the_selection_when_its_row_disappears() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Documents/Guide.txt", b"guide"),
            (b"README.txt", b"readme"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let documents = RowKey::Folder("Documents/".into());
    let select = |workspace: &mut ArchiveWorkspace, key: &RowKey| {
        workspace.select_row_key(key, egui::Modifiers::NONE, &context);
        finish_job(workspace);
        assert!(workspace.row_selected(key), "{key:?}");
        assert!(workspace.toolbar_state().can_delete);
    };
    let nothing_to_act_on = |workspace: &ArchiveWorkspace, change: &str| {
        assert_eq!(workspace.selection_count(), 0, "{change}");
        assert_eq!(workspace.selected, None, "{change}");
        assert_eq!(workspace.selected_folder, None, "{change}");
        assert_eq!(workspace.selected_folder_to_open(), None, "{change}");
        assert!(!workspace.toolbar_state().can_delete, "{change}");
    };

    for flat in [ViewMode::List, ViewMode::FlatList] {
        workspace.set_view(ViewMode::Outline, &context);
        finish_job(&mut workspace);
        select(&mut workspace, &documents);
        workspace.set_view(flat, &context);
        finish_job(&mut workspace);
        nothing_to_act_on(&workspace, &format!("{flat:?} lists no folders"));
    }

    workspace.set_view(ViewMode::Outline, &context);
    finish_job(&mut workspace);
    workspace.toggle_folder("Documents/".into(), &context);
    finish_job(&mut workspace);
    let guide = workspace
        .rows
        .iter()
        .find(|row| row.depth == 1)
        .map(|row| row_key(workspace.document.as_ref().unwrap(), *row))
        .expect("Guide.txt inside the open folder");
    select(&mut workspace, &guide);
    workspace.toggle_folder("Documents/".into(), &context);
    finish_job(&mut workspace);
    nothing_to_act_on(&workspace, "the folder closed over the file");

    // Opening the folder again does not select the file again.
    workspace.toggle_folder("Documents/".into(), &context);
    finish_job(&mut workspace);
    nothing_to_act_on(&workspace, "the folder opened again");

    // The closed folder itself is still listed.
    select(&mut workspace, &documents);
    workspace.toggle_folder("Documents/".into(), &context);
    finish_job(&mut workspace);
    assert!(workspace.row_selected(&documents));

    // A search lists only the matches.
    workspace.dispatch_command(WorkspaceCommand::SearchQuery("readme".into()), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.rows.len(), 1);
    nothing_to_act_on(&workspace, "the search left the folder out");
}

/// The arrow keys go on from the folder that closed over the selected row.
/// The folder is not selected, because Delete would then act on all of it.
#[test]
fn the_arrow_keys_continue_from_a_folder_that_closed_over_the_selection() {
    use egui::{Key, Modifiers};

    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Archive/First.txt", b"first"),
            (b"Documents/Nested/Guide.txt", b"guide"),
            (b"README.txt", b"readme"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    let size = egui::vec2(1280.0, 620.0);
    let press = |workspace: &mut ArchiveWorkspace, key, modifiers| {
        native_workspace_frame_with(
            &context,
            workspace,
            size,
            1,
            archive_key(key, modifiers),
            modifiers,
        );
        finish_job(workspace);
    };
    let folder = |path: &str| RowKey::Folder(path.into());
    let documents = folder("Documents/");
    let close_over_the_guide = |workspace: &mut ArchiveWorkspace| {
        for path in ["Documents/", "Documents/Nested/"] {
            if !workspace.expanded_folders.contains(path) {
                workspace.toggle_folder(path.into(), &context);
                finish_job(workspace);
            }
        }
        let document = workspace.document.clone().unwrap();
        let guide = workspace.rows.iter().position(|row| row.depth == 2);
        let guide = row_key(&document, workspace.rows[guide.expect("Guide.txt")]);
        workspace.select_row_key(&guide, Modifiers::NONE, &context);
        finish_job(workspace);
        workspace.toggle_folder("Documents/".into(), &context);
        finish_job(workspace);
        assert_eq!(workspace.selection_count(), 0);
        guide
    };
    let only_selected = |workspace: &ArchiveWorkspace, key: &RowKey| {
        assert_eq!(workspace.selection_count(), 1, "{key:?}");
        assert!(workspace.row_selected(key), "{key:?}");
    };

    // The nearest folder that is still listed is two levels up.
    close_over_the_guide(&mut workspace);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let update = output.platform_output.accesskit_update.unwrap();
    let node = |id| {
        let found = update.nodes.iter().find(|(node_id, _)| *node_id == id);
        found.map(|(_, node)| node)
    };
    let followed = node(update.focus)
        .and_then(egui::accesskit::Node::active_descendant)
        .and_then(node)
        .expect("a screen reader follows the folder");
    assert!(followed.label().unwrap().starts_with("Documents"));
    assert_eq!(followed.is_selected(), Some(false));
    press(&mut workspace, Key::ArrowUp, Modifiers::NONE);
    only_selected(&workspace, &folder("Archive/"));
    close_over_the_guide(&mut workspace);
    press(&mut workspace, Key::ArrowDown, Modifiers::SHIFT);
    only_selected(&workspace, &RowKey::Entry(2));

    // Right opens the folder again, and the next Right goes into it.
    let guide = close_over_the_guide(&mut workspace);
    press(&mut workspace, Key::ArrowRight, Modifiers::NONE);
    assert!(workspace.expanded_folders.contains("Documents/"));
    assert_eq!(workspace.selection_count(), 0);
    press(&mut workspace, Key::ArrowRight, Modifiers::NONE);
    only_selected(&workspace, &folder("Documents/Nested/"));

    // The rest of a selection stays, and the arrows still start at the folder.
    workspace.select_row_key(&RowKey::Entry(2), Modifiers::NONE, &context);
    workspace.select_row_key(&guide, Modifiers::COMMAND, &context);
    assert_eq!(workspace.selection_count(), 2);
    workspace.toggle_folder("Documents/".into(), &context);
    finish_job(&mut workspace);
    only_selected(&workspace, &RowKey::Entry(2));
    press(&mut workspace, Key::ArrowUp, Modifiers::NONE);
    only_selected(&workspace, &folder("Archive/"));

    // A click elsewhere puts the keyboard there.
    close_over_the_guide(&mut workspace);
    workspace.select_row_key(&folder("Archive/"), Modifiers::NONE, &context);
    finish_job(&mut workspace);
    press(&mut workspace, Key::ArrowDown, Modifiers::NONE);
    only_selected(&workspace, &documents);
}

#[test]
fn clearing_the_selection_removes_the_preview_from_the_status() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    workspace.preview_selected(&context);
    finish_job(&mut workspace);
    assert!(workspace.preview.is_some());
    assert!(
        workspace.status.starts_with("Previewed "),
        "{}",
        workspace.status
    );
    workspace.clear_selection();
    assert!(workspace.preview.is_none());
    assert_eq!(workspace.status, "");

    // A status set after the preview stays when the preview goes.
    workspace.select_row(0, egui::Modifiers::NONE);
    workspace.preview_selected(&context);
    finish_job(&mut workspace);
    workspace.status = "Copied 1 item".into();
    workspace.clear_selection();
    assert_eq!(workspace.status, "Copied 1 item");
}

#[cfg(target_os = "macos")]
#[test]
fn mac_filename_review_requires_a_header_and_reopens_with_the_chosen_one() {
    use FilenameReviewAction as Action;
    let fixture = Fixture::name_evidence();
    let before = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_filename_review_attached(true);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    workspace.dispatch_command(WorkspaceCommand::FilenameEncoding, &context);
    finish_job(&mut workspace);
    let review = workspace.native_filename_review().unwrap();
    assert!(
        !review.can_apply,
        "Automatic has no answer to conflicting headers"
    );
    assert!(review.summary.contains("header"), "{}", review.summary);
    workspace.answer_native_filename_review(Action::Apply, &context);
    finish_job(&mut workspace);
    assert!(workspace.filename_review.open);
    workspace.answer_native_filename_review(Action::Scope(2), &context);
    finish_job(&mut workspace);
    let form = workspace.native_filename_review().unwrap();
    let value = "Local header Unicode name: Local name.txt";
    let choice = form
        .encodings
        .iter()
        .position(|label| label == value)
        .unwrap();
    workspace.answer_native_filename_review(Action::Encoding(choice), &context);
    assert!(!workspace.native_filename_review().unwrap().can_apply);
    finish_job(&mut workspace);
    assert!(workspace.native_filename_review().unwrap().can_apply);
    workspace.answer_native_filename_review(Action::Apply, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.selected, Some(0));
    assert!(!workspace.has_staged_edits());
    workspace.dispatch_command(WorkspaceCommand::FilenameEncoding, &context);
    finish_job(&mut workspace);
    workspace.answer_native_filename_review(Action::Scope(2), &context);
    finish_job(&mut workspace);
    let form = workspace.native_filename_review().unwrap();
    assert_eq!(
        form.encodings[form.encoding], value,
        "Show the actual entry policy"
    );
    workspace.answer_native_filename_review(Action::Reset, &context);
    finish_job(&mut workspace);
    let form = workspace.native_filename_review().unwrap();
    assert_eq!(form.encodings[form.encoding], "Automatic");
    assert!(
        form.can_apply,
        "An explicit reset may restore the original unresolved reading"
    );
    workspace.answer_native_filename_review(Action::Cancel, &context);
    assert_eq!(
        workspace.policy.choice_for(0).representation,
        Some(NameCandidateId::LocalUnicode(0))
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_filename_review_switching_scope_does_not_replace_other_entries_decisions() {
    use super::filename_review::ReviewScope;
    use FilenameReviewAction as Action;
    let fixture = Fixture::new(b"A.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"A\x9b.txt", b"first"), (b"B\x9b.txt", b"second")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_filename_review_attached(true);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    for id in 0..2 {
        workspace.preview_filename_choice(
            ReviewScope::Entry(id),
            FilenameChoice {
                encoding: Some(FilenameEncoding::Cp850),
                ..Default::default()
            },
            &context,
        );
        accept_filename_review(&mut workspace, &context);
    }
    let initial = workspace.policy.clone();
    assert_eq!(initial.entries.len(), 2);
    workspace.dispatch_command(WorkspaceCommand::FilenameEncoding, &context);
    finish_job(&mut workspace);
    for action in [
        Action::Scope(2),
        Action::Reset,
        Action::Scope(0),
        Action::Scope(2),
    ] {
        workspace.answer_native_filename_review(action, &context);
        finish_job(&mut workspace);
    }
    let form = workspace.native_filename_review().unwrap();
    assert_eq!(form.encodings[form.encoding], "CP850 (DOS Latin-1)");
    workspace.answer_native_filename_review(Action::Reset, &context);
    finish_job(&mut workspace);
    workspace.answer_native_filename_review(Action::Scope(0), &context);
    accept_filename_review(&mut workspace, &context);
    assert_eq!(
        workspace.policy, initial,
        "Reset on a single entry must not clear the whole archive"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn mac_filename_review_requires_a_separate_comment_codec_before_staging() {
    use FilenameReviewAction as Action;
    let fixture = Fixture::new(b"Troms\x9b.txt");
    // Give the single stored record a legacy Windows-1252 comment.
    let mut before = fs::read(&fixture.path).unwrap();
    let end = before.len() - 22;
    let size = u32::from_le_bytes(before[end + 12..end + 16].try_into().unwrap());
    let start = end - usize::try_from(size).unwrap();
    before[start + 32..start + 34].copy_from_slice(&4u16.to_le_bytes());
    before[end + 12..end + 16].copy_from_slice(&(size + 4).to_le_bytes());
    before.splice(end..end, *b"Caf\xe9");
    fs::write(&fixture.path, &before).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_filename_review_attached(true);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    workspace.dispatch_command(WorkspaceCommand::FilenameEncoding, &context);
    finish_job(&mut workspace);
    workspace.answer_native_filename_review(Action::Scope(2), &context);
    finish_job(&mut workspace);
    let form = workspace.native_filename_review().unwrap();
    assert_eq!(form.scopes[2], "Only Troms¢.txt");
    let index = form
        .encodings
        .iter()
        .position(|v| v == "CP850 (DOS Latin-1)")
        .unwrap();
    workspace.answer_native_filename_review(Action::Encoding(index), &context);
    accept_filename_review(&mut workspace, &context);
    workspace.dispatch_command(WorkspaceCommand::ConvertFilenamesToUtf8, &context);
    finish_job(&mut workspace);
    let form = workspace.native_filename_review().unwrap();
    assert!(!form.can_apply);
    assert!(
        form.summary.contains("explicit comment encoding"),
        "{}",
        form.summary
    );
    let index = form
        .encodings
        .iter()
        .position(|v| v == "Windows-1252 (Western European)")
        .unwrap();
    workspace.answer_native_filename_review(Action::Encoding(index), &context);
    finish_job(&mut workspace);
    let form = workspace.native_filename_review().unwrap();
    assert!(form.can_apply, "{}", form.summary);
    let details = form.preview.unwrap().detail(0).unwrap();
    assert!(details.contains("Proposed comment: Café"), "{details}");
    assert!(details.contains("UTF-8 comment bytes: 43 61 66 C3 A9"));
    assert!(details.contains("UTF-8 name bytes: 54 72 6F 6D 73 C3 B8 2E 74 78 74"));
    accept_filename_review(&mut workspace, &context);
    assert!(workspace.has_staged_edits());
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits());
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    finish_job(&mut workspace);
    let output = fixture.directory.join("Routes.zip");
    workspace.start_save_as(output, &context);
    wait_for_save_review(&mut workspace);
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
    assert!(!fixture.directory.join("Routes.zip").exists());
    workspace.answer_save_review(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    let converted = workspace.document.as_ref().unwrap().entry(0).unwrap();
    assert_eq!(converted.name.display, "Tromsø.txt");
    assert_eq!(converted.raw_comment_hex.to_ascii_lowercase(), "436166c3a9");
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_filename_review_compares_the_two_zip_headers_and_converted_bytes() {
    use FilenameReviewAction as Action;
    let fixture = Fixture::name_evidence();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_filename_review_attached(true);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    workspace.dispatch_command(WorkspaceCommand::FilenameEncoding, &context);
    finish_job(&mut workspace);
    let details = workspace
        .native_filename_review()
        .unwrap()
        .preview
        .unwrap()
        .detail(0)
        .unwrap();
    assert!(
        details.contains("Central directory bytes: 6C 65 67 61 63 79 2E 74 78 74"),
        "{details}"
    );
    assert!(
        details.contains("Local header bytes: 6C 65 67 61 63 79 2E 74 78 74"),
        "{details}"
    );
    assert!(details.contains("Central directory Unicode name: Central name.txt"));
    assert!(details.contains("Local header Unicode name: Local name.txt"));
    workspace.answer_native_filename_review(Action::Cancel, &context);
    workspace.choose_name_candidate(0, NameCandidateId::LocalUnicode(0), &context);
    accept_filename_review(&mut workspace, &context);
    workspace.dispatch_command(WorkspaceCommand::ConvertFilenamesToUtf8, &context);
    finish_job(&mut workspace);
    let form = workspace.native_filename_review().unwrap();
    assert!(form.can_apply, "{}", form.summary);
    let details = form.preview.unwrap().detail(0).unwrap();
    assert!(
        details.contains("UTF-8 name bytes: 4C 6F 63 61 6C 20 6E 61 6D 65 2E 74 78 74"),
        "{details}"
    );
    assert!(details.contains("Central directory UTF-8 flag: off → on"));
    assert!(details.contains("Local header UTF-8 flag: off → on"));
    assert!(details.contains("Central directory fields removed: 0x7075"));
    assert!(details.contains("Local header fields removed: 0x7075"));
    assert!(!workspace.has_staged_edits());
}

#[test]
fn choosing_name_evidence_preserves_selection_staged_edits_and_original_bytes() {
    let fixture = Fixture::name_evidence();
    let before = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    workspace.choose_name_candidate(0, NameCandidateId::CentralUnicode(0), &context);
    accept_filename_review(&mut workspace, &context);
    workspace.preview_selected(&context);
    finish_job(&mut workspace);
    assert!(
        workspace.preview.is_some(),
        "the original interpretation has a prepared preview"
    );
    let original_generation = workspace.generation;
    let original_snapshot = workspace.document.as_ref().unwrap().snapshot.id.clone();
    workspace.choose_name_candidate(0, NameCandidateId::LocalUnicode(77), &context);
    assert_eq!(
        workspace.generation, original_generation,
        "unlisted evidence is not applied"
    );
    assert!(workspace.preview.is_some());
    assert_eq!(
        workspace.policy.entries[&0].representation,
        Some(NameCandidateId::CentralUnicode(0))
    );
    workspace.choose_name_candidate(0, NameCandidateId::LocalUnicode(0), &context);
    assert_eq!(workspace.generation, original_generation);
    assert!(
        workspace.preview.is_some(),
        "review leaves the active document untouched"
    );
    accept_filename_review(&mut workspace, &context);
    assert!(workspace.preview.is_none());
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.id, original_snapshot);
    assert_eq!(document.entry(0).unwrap().name.display, "Local name.txt");
    assert_eq!(workspace.selected, Some(0));
    assert!(!workspace.toolbar_state().dirty);

    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(0),
            name: "Intended name.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().dirty);
    workspace.choose_name_candidate(0, NameCandidateId::CentralUnicode(0), &context);
    accept_filename_review(&mut workspace, &context);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.id, original_snapshot);
    assert_eq!(document.entry(0).unwrap().name.display, "Intended name.txt");
    assert_eq!(
        document.entry(0).unwrap().name.provenance,
        NameProvenance::StagedRename
    );
    assert_eq!(workspace.selected, Some(0));
    assert!(workspace.toolbar_state().dirty);
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .entry(0)
            .unwrap()
            .name
            .display,
        "Central name.txt"
    );
    assert!(!workspace.toolbar_state().dirty);
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
    let current_generation = workspace.generation;
    workspace.source_changed = true;
    workspace.choose_name_candidate(0, NameCandidateId::LocalUnicode(0), &context);
    assert_eq!(
        workspace.generation, current_generation,
        "invalidated sources cannot accept a stale choice"
    );
    assert!(workspace.current.is_none());
    assert_eq!(
        workspace.policy.entries[&0].representation,
        Some(NameCandidateId::CentralUnicode(0))
    );
}

#[test]
fn inspector_name_choice_dispatches_a_representation_instead_of_raw_recovery() {
    let fixture = Fixture::name_evidence();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    let size = egui::vec2(1400.0, 1100.0);
    // First pass establishes layout; the next pass contains settled disclosure text.
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let (disclosure, clip) =
        painted_text_rect(&output, "Filename and archive metadata").expect("filename disclosure");
    if workspace.uses_inspector_tabs() {
        assert!(clip.contains_rect(disclosure));
        click_workspace(
            &context,
            &mut workspace,
            size,
            disclosure.center(),
            egui::PointerButton::Primary,
            2,
        );
    }
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        5,
        vec![
            egui::Event::PointerMoved(clip.center()),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -200.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let mut output = output;
    for frame in 6..11 {
        output = native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
    }
    let (candidate, clip) = painted_text_rect(&output, "Local header Unicode name: Local name.txt")
        .expect("local Unicode candidate is visible in the inspector");
    assert!(
        clip.contains_rect(candidate),
        "the complete choice is available after scrolling"
    );
    click_workspace(
        &context,
        &mut workspace,
        size,
        candidate.center(),
        egui::PointerButton::Primary,
        11,
    );
    finish_job(&mut workspace);
    assert!(workspace.filename_review.open);
    assert!(!workspace.policy.entries.contains_key(&0));
    accept_filename_review(&mut workspace, &context);
    let choice = workspace
        .policy
        .entries
        .get(&0)
        .expect("explicit entry choice");
    assert_eq!(
        choice.representation,
        Some(NameCandidateId::LocalUnicode(0))
    );
    assert_eq!(choice.encoding, None);
    assert!(!choice.recovery);
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .entry(0)
            .unwrap()
            .name
            .display,
        "Local name.txt"
    );
    assert!(!workspace.toolbar_state().dirty);
}

#[test]
fn inspector_encoding_trigger_fits_when_zoom_leaves_a_narrow_pane() {
    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let value = "Selected archive name";
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(125.0, 280.0),
            )),
            ..Default::default()
        },
        |ui| {
            let available = ui.available_rect_before_wrap();
            let button = row_menu::native_choice_button(ui, "Filename encoding", value, 160.0);
            assert!(
                available.contains_rect(button.rect),
                "{available:?} vs {:?}",
                button.rect
            );
        },
    );
    output.textures_delta.clear();
    let update = output.platform_output.accesskit_update.unwrap();
    let label = row_menu::popup_name(context.os(), "Filename encoding", value);
    assert!(update.nodes.iter().any(|(_, node)| {
        node.role() == egui::accesskit::Role::ComboBox
            && node.label() == Some(label.as_str())
            && node.value() == Some(value)
    }));
}

/// A shortened label leaves out the middle, and with it the last digits of the
/// number, in which these code pages differ.
#[test]
fn inspector_encoding_trigger_shows_every_label_whole() {
    let context = egui::Context::default();
    configure_style(&context);
    for encoding in FilenameEncoding::ALL {
        let label = encoding.label();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            row_menu::native_choice_button(ui, "Filename encoding", label, ENCODING_BUTTON_WIDTH);
        });
        output.textures_delta.clear();
        assert!(painted_text_rect(&output, label).is_some(), "{label}");
    }
}

#[test]
fn inspector_entry_encoding_menu_reviews_one_entry_and_rejects_stale_answers() {
    use super::filename_review::{PreparedChange, ReviewScope};

    let fixture = Fixture::new(b"unused.txt");
    let original = stored_zip_entries(&[(b"S\x9bren.txt", b"first"), (b"other.txt", b"second")]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.set_native_context_menus(true);
    let initial = FilenameChoice {
        encoding: Some(FilenameEncoding::Cp437),
        ..FilenameChoice::default()
    };
    workspace.preview_filename_choice(ReviewScope::Entry(0), initial, &context);
    accept_filename_review(&mut workspace, &context);
    workspace.selected = Some(0);
    workspace.selected_entries = BTreeSet::from([0]);

    let size = egui::vec2(1400.0, 1300.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    if painted_text_rect(&output, "Override this entry's filename interpretation").is_none() {
        let (header, clip) = painted_text_rect(&output, "Filename and archive metadata")
            .expect("filename metadata disclosure");
        assert!(clip.contains_rect(header));
        click_workspace(
            &context,
            &mut workspace,
            size,
            header.center(),
            egui::PointerButton::Primary,
            3,
        );
    }
    let output = native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
    let (trigger, clip) = painted_text_rect(&output, FilenameEncoding::Cp437.label())
        .expect("the active filename encoding");
    assert!(clip.contains_rect(trigger));
    let click = trigger.center();
    click_workspace(
        &context,
        &mut workspace,
        size,
        click,
        egui::PointerButton::Primary,
        7,
    );
    let menu = workspace
        .take_context_menu()
        .expect("the system owns the encoding popup");
    let checked = menu.entries.iter().find(|item| {
        matches!(
            item,
            MenuEntry::Item {
                checked: Some(true),
                radio: true,
                ..
            }
        )
    });
    assert!(
        matches!(checked, Some(MenuEntry::Item { title, .. }) if title == FilenameEncoding::Cp437.label())
    );
    let cp850 = menu
        .entries
        .iter()
        .position(|item| {
            matches!(item,
                MenuEntry::Item { title, .. } if title == FilenameEncoding::Cp850.label()
            )
        })
        .unwrap();

    // The target changed while the system menu tracked the pointer.
    workspace.selected = Some(1);
    workspace.answer_context_menu(Some(cp850), &context);
    assert!(!workspace.filename_review.open);
    assert_eq!(workspace.policy.entries.get(&0), Some(&initial));

    workspace.selected = Some(0);
    native_workspace_frame(&context, &mut workspace, size, 10, vec![]);
    click_workspace(
        &context,
        &mut workspace,
        size,
        click,
        egui::PointerButton::Primary,
        11,
    );
    assert!(workspace.take_context_menu().is_some());
    workspace.answer_context_menu(Some(cp850), &context);
    finish_job(&mut workspace);
    assert!(workspace.filename_review.open);
    assert_eq!(workspace.filename_review.scope, ReviewScope::Entry(0));
    assert_eq!(workspace.policy.entries.get(&0), Some(&initial));
    let PreparedChange::Interpretation(preview) =
        &workspace.filename_review.prepared.as_ref().unwrap().change
    else {
        panic!("entry interpretation preview");
    };
    assert_eq!(preview.rows.len(), 1);
    assert_eq!(preview.rows[0].proposed_path, "Søren.txt");
    workspace.cancel_filename_review();
    assert_eq!(workspace.policy.entries.get(&0), Some(&initial));
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn encoding_change_keeps_entry_identity_raw_names_and_source_bytes() {
    let fixture = Fixture::new("Привет.txt".as_bytes());
    let document = fixture.document();
    let before = fs::read(&fixture.path).expect("source bytes before reinterpretation");
    let original_name = document.snapshot.entries[0].raw_name_hex.clone();
    let original_id = document.snapshot.id.clone();
    let mut policy = FilenamePolicy::default();
    policy.archive.encoding = Some(FilenameEncoding::Utf8);
    let cancel = CancellationToken::new();
    let interpreted = reinterpret(&document.snapshot, &policy, &cancel).expect("reinterpret name");
    let interpreted = Arc::new(PreparedDocument::new(interpreted, &cancel).expect("prepare names"));
    let current = Ticket {
        generation: 2,
        request: 1,
    };
    let mut workspace = ArchiveWorkspace {
        document: Some(document),
        selected: Some(0),
        current: Some(current),
        generation: 2,
        request: 1,
        policy,
        ..Default::default()
    };
    workspace.apply(document_reply(current, interpreted));
    let snapshot = &workspace
        .document
        .as_ref()
        .expect("interpreted document")
        .snapshot;
    assert_eq!(snapshot.id, original_id);
    assert_eq!(snapshot.entries[0].raw_name_hex, original_name);
    assert_eq!(snapshot.entries[0].name.display, "Привет.txt");
    assert_eq!(snapshot.entries[0].id, 0);
    assert_eq!(workspace.selected, Some(0));
    assert_eq!(
        workspace.policy.archive.encoding,
        Some(FilenameEncoding::Utf8)
    );
    assert_eq!(
        fs::read(&fixture.path).expect("source bytes after reinterpretation"),
        before
    );
}

#[test]
fn search_preserves_pending_name_policy_and_cancel_restores_the_applied_view() {
    let fixture = Fixture::new(b"folder/entry.txt");
    let document = fixture.document();
    let (worker, incoming, _outgoing) = Worker::test_channels();
    let mut workspace = ArchiveWorkspace {
        worker: Some(worker),
        document: Some(document),
        generation: 2,
        query: "new query".into(),
        applied_query: "old query".into(),
        applied_folder: Some("folder/".into()),
        ..Default::default()
    };
    workspace.policy.archive.encoding = Some(FilenameEncoding::Cp866);
    workspace.filter(&egui::Context::default());
    let request = incoming.try_recv().expect("queued request");
    match request.task {
        Task::Reinterpret { policy, query, .. } => {
            assert_eq!(policy.archive.encoding, Some(FilenameEncoding::Cp866));
            assert_eq!(query, "new query");
        }
        _ => panic!("a search must retain the pending name reinterpretation"),
    }
    workspace.cancel();
    assert!(request.cancel.is_cancelled());
    assert_eq!(workspace.policy, FilenamePolicy::default());
    assert_eq!(workspace.query, "old query");
    assert_eq!(workspace.folder.as_deref(), Some("folder/"));
}

/// An extraction runs beside the window (#46): reading the archive does
/// not stop it, Stop reaches it, and a result that raced Stop is reported
/// as it is.
#[test]
fn extraction_runs_beside_the_window_and_reports_a_result_that_raced_stop() {
    let fixture = Fixture::new(b"entry.txt");
    let document = fixture.document();
    let (worker, _worker_requests, _outgoing) = Worker::test_channels();
    let mut workspace = ArchiveWorkspace {
        worker: Some(worker),
        document: Some(document.clone()),
        rows: vec![ViewRow {
            column: None,
            entry: Some(0),
            folder: None,
            depth: 0,
            enclosed: 0,
        }],
        selected: Some(0),
        selected_entries: BTreeSet::from([0]),
        generation: 1,
        ..Default::default()
    };
    let held = hold_jobs(&mut workspace);
    let context = egui::Context::default();
    choose_extraction_parent(&mut workspace, ExtractionScope::Selected);
    start_default_extraction(&mut workspace, &context);
    let request = held.try_recv().expect("extraction request");
    assert!(matches!(request.task, Task::Extract { .. }));
    assert!(workspace.current.is_none(), "the worker stays free");
    workspace.filter(&context);
    workspace.change_policy(FilenamePolicy::default(), &context);
    workspace.preview_selected(&context);
    assert!(
        !request.cancel.is_cancelled(),
        "read actions must not cancel filesystem work"
    );
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    assert!(request.cancel.is_cancelled());
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Running {
            cancel_requested: true,
            ..
        }
    ));
    held.send(Reply {
        ticket: request.ticket,
        result: Ok(Completed::Extraction(Box::new(extraction_report(
            ExtractionStatus::Completed,
        )))),
    });
    workspace.poll();
    assert!(matches!(
        &workspace.extraction.state,
        ExtractionState::Finished(Ok(report)) if report.status == ExtractionStatus::Completed
    ));
    assert!(
        workspace.status.starts_with("Extracted"),
        "completion racing cancellation must remain truthful"
    );
    assert_eq!(workspace.selected_entries, BTreeSet::from([0]));
    assert!(workspace.operations.is_idle());
}

/// The memory the user agreed to belongs to the document: the open that
/// asked for it keeps it, and another document starts without it.
#[test]
fn agreed_memory_belongs_to_one_document() {
    use arcforge_core::archive::DecoderMemory;
    const GIB: u64 = 1024 * 1024 * 1024;
    let fixture = Fixture::new(b"entry.txt");
    let request = Request {
        edition: arcforge_core::BuildVariant::Full.into(),
        zip_write_profile: Default::default(),
        order: columns::Order::default(),
        ticket: Ticket {
            generation: 1,
            request: 1,
        },
        cancel: CancellationToken::new(),
        task: Task::Open {
            path: fixture.path.clone(),
            policy: FilenamePolicy::default(),
            preferences: None,
            how: crate::jobs::OpenAs::Document,
            mode: crate::jobs::ViewMode::Outline,
            password: None,
            open_as: None,
            sidecars: Vec::new(),
            memory: Some(2 * GIB),
        },
    };
    let report: jobs::ReportProgress = Arc::new(|_| {});
    let Ok(Completed::Document { document, .. }) = jobs::execute(&request, &report) else {
        panic!("the fixture opens");
    };
    assert_eq!(document.decoder_memory(), DecoderMemory::Agreed(2 * GIB));
    // A smaller amount agreed later does not lower it.
    document.agree_memory(Some(GIB));
    assert_eq!(document.agreed_memory(), Some(2 * GIB));
    assert_eq!(
        fixture.document().decoder_memory(),
        DecoderMemory::Available
    );
}

/// The capture-only memory source is one for the process: a test that sets
/// it, or runs the capture scenes that do, holds this while it runs.
#[cfg(feature = "native-capture")]
pub(super) fn hold_capture_memory() -> impl Drop {
    struct Restore {
        _lock: std::sync::MutexGuard<'static, ()>,
    }
    impl Drop for Restore {
        fn drop(&mut self) {
            arcforge_core::archive::memory::capture_memory::set(None);
        }
    }

    static MEMORY: std::sync::Mutex<()> = std::sync::Mutex::new(());
    Restore {
        _lock: MEMORY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    }
}

/// Scenes 107 and 108 use this checksummed, single-block Zstandard
/// frame. The content is small but the declared window is 512 MiB.
#[cfg(feature = "native-capture")]
const LONG_WINDOW_TEXT: &[u8] = b"Field notes, kept in a frame with a 512 MiB window.\n";

#[cfg(feature = "native-capture")]
fn long_window(fixture: &Fixture) -> PathBuf {
    let path = fixture.directory.join("Long Window.zst");
    let hex: String = include_str!("../../../tests/fixtures/long-window-zstd.hex")
        .split_whitespace()
        .collect();
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    fs::write(&path, bytes).unwrap();
    path
}

/// What capture scene 108 shows (#579), with the capture-only memory
/// source: a Zstandard frame whose decoder needs 514 MiB opens while plenty
/// is available, and its test, with 64 MiB available, stops before
/// decoding and asks in the memory alert. No real dialog is shown: the
/// test's presenter leaves the alert unanswered, on every platform.
#[cfg(feature = "native-capture")]
#[test]
fn a_test_past_the_memory_available_asks_in_the_memory_alert() {
    use arcforge_core::archive::memory::capture_memory;
    let _memory = hold_capture_memory();
    let fixture = Fixture::new(b"unused.txt");
    let path = long_window(&fixture);
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_alerts(Box::new(|_, _| Box::pin(std::future::pending())));
    capture_memory::set(Some(64 << 30));
    workspace.open(path, &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    capture_memory::set(Some(64 << 20));
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    capture_memory::set(None);
    assert!(workspace.memory_prompt_on_screen(), "{}", workspace.status);
    assert!(workspace.capture_memory_alert().is_none());
    workspace.service_native_picker(&NoNativeParent, &context);
    let alert = workspace.capture_memory_alert().unwrap();
    assert_eq!(alert.question, "Allow ArcForge to use 514 MiB of memory?");
    assert!(
        alert.detail.contains("64 MiB is available now"),
        "{}",
        alert.detail
    );
    assert_eq!(
        workspace.error.as_deref(),
        Some("decoding needs 514 MiB of memory, and 64 MiB is available now")
    );
}

pub(crate) fn extraction_report(status: ExtractionStatus) -> ExtractionReport {
    ExtractionReport {
        destination: "new-output".into(),
        destination_created: true,
        status,
        entries_planned: 1,
        completed_entries: vec![0],
        files_written: 1,
        links_created: 0,
        directories_created: 0,
        directories_merged: 0,
        replaced: Vec::new(),
        kept_both: Vec::new(),
        changed_names: Vec::new(),
        guessed_names: Vec::new(),
        relative_paths: 0,
        relative_links: 0,
        outputs: Vec::new(),
        #[cfg(target_os = "macos")]
        retained: None,
        skipped: Vec::new(),
        damage: None,
        archive_damage: None,
        contents_in_doubt: false,
        bytes_written: 16,
        crc32_verified: status == ExtractionStatus::Completed,
        incomplete: None,
        error: None,
        download_mark: arcforge_core::archive::DownloadMarkOutcome::Absent,
        metadata: None,
        metadata_policy: None,
        warnings: Vec::new(),
        apple_double: Vec::new(),
    }
}

/// Only the presented extraction's reports reach the sheet (#46).
#[test]
fn extraction_progress_is_job_bound_and_preflight_failure_retains_selection() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let held = hold_jobs(&mut workspace);
    workspace.selected = Some(0);
    workspace.selected_entries = BTreeSet::from([0]);
    choose_extraction_parent(&mut workspace, ExtractionScope::Selected);
    start_default_extraction(&mut workspace, &context);
    let extraction = held.try_recv().expect("extraction request");
    // The progress sheet is hidden, and the archive is tested meanwhile.
    workspace.close_extraction_sheet();
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let test = held.try_recv().expect("test request");
    let progress = ExtractionProgress {
        phase: ExtractionPhase::Extracting,
        completed_entries: 0,
        total_entries: 1,
        bytes_written: 8,
        total_bytes: 16,
        current_entry: Some(0),
    };
    let queue = workspace.operations.queue.as_ref().unwrap();
    queue.report(
        held.job(test.ticket),
        jobs::JobProgress::Extraction(progress.clone()),
    );
    workspace.poll();
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Running { progress: None, .. }
    ));
    let queue = workspace.operations.queue.as_ref().unwrap();
    queue.report(
        held.job(extraction.ticket),
        jobs::JobProgress::Extraction(progress),
    );
    workspace.poll();
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Running {
            progress: Some(ExtractionProgress {
                bytes_written: 8,
                ..
            }),
            ..
        }
    ));
    held.send(Reply {
        ticket: extraction.ticket,
        result: Err(ArchiveError::Unsupported(
            "ambiguous filename; choose an encoding".into(),
        )),
    });
    workspace.poll();
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Finished(Err(_))
    ));
    assert_eq!(workspace.selected_entries, BTreeSet::from([0]));
    assert!(workspace.document.is_some());
    // A single file goes directly into the chosen folder.
    assert_eq!(workspace.status, "Extraction wrote nothing to the folder.");
}

#[test]
fn worker_keeps_a_cancelled_pending_extraction_until_its_result() {
    let fixture = Fixture::new(b"entry.txt");
    let (mut worker, incoming, outgoing) = Worker::test_channels();
    let readonly = Ticket {
        generation: 1,
        request: 1,
    };
    let extraction = Ticket {
        generation: 1,
        request: 2,
    };
    let next = Ticket {
        generation: 1,
        request: 3,
    };
    let open_request = |ticket| Request {
        edition: arcforge_core::BuildVariant::Full.into(),
        zip_write_profile: Default::default(),
        order: columns::Order::default(),
        ticket,
        cancel: CancellationToken::new(),
        task: Task::Open {
            path: "unused.zip".into(),
            policy: FilenamePolicy::default(),
            preferences: None,
            how: crate::jobs::OpenAs::Document,
            mode: crate::jobs::ViewMode::Outline,
            password: None,
            open_as: None,
            sidecars: Vec::new(),
            memory: None,
        },
    };
    worker
        .submit(open_request(readonly))
        .expect("occupy request slot");
    let cancel = CancellationToken::new();
    worker
        .submit(Request {
            edition: arcforge_core::BuildVariant::Full.into(),
            zip_write_profile: Default::default(),
            order: columns::Order::default(),
            ticket: extraction,
            cancel: cancel.clone(),
            task: Task::Extract {
                document: fixture.document(),
                selection: ExtractionSelection::All,
                folders: BTreeSet::new(),
                destination: "new-output".into(),
                options: ExtractionOptions::default(),
                ask_mac_metadata: false,
                filter: None,
                after: None,
            },
        })
        .expect("pending extraction");
    assert!(worker.submit(open_request(next)).is_err());
    assert!(
        !cancel.is_cancelled(),
        "rejected request must not cancel extraction"
    );
    worker.cancel();
    assert!(cancel.is_cancelled());
    assert_eq!(
        incoming.try_recv().expect("old queued request").ticket,
        readonly
    );
    worker.poll().expect("flush cancelled extraction");
    let request = incoming
        .try_recv()
        .expect("cancelled extraction still reaches worker");
    assert_eq!(request.ticket, extraction);
    assert!(request.cancel.is_cancelled());
    outgoing
        .send(Reply {
            ticket: extraction,
            result: Err(ArchiveError::Cancelled),
        })
        .expect("terminal result");
    assert_eq!(worker.poll().expect("collect terminal result").len(), 1);
    worker
        .submit(open_request(next))
        .expect("next operation allowed after result");
}

#[cfg(unix)]
#[test]
fn default_extraction_path_preserves_native_non_utf8_bytes() {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    let source = PathBuf::from(std::ffi::OsString::from_vec(
        b"/tmp/archive-\xff.zip".to_vec(),
    ));
    let destination = default_extraction_destination(&source);
    assert_eq!(
        destination.as_os_str().as_bytes(),
        b"/tmp/archive-\xff-extracted"
    );
}

#[test]
fn extraction_review_preserves_unicode_filesystem_paths() {
    assert_extraction_review_preserves_native_paths(
        OsStr::new("архив-東京.zip"),
        OsStr::new("архив-東京-extracted"),
        OsStr::new("назначение-資料"),
    );
}

// macOS filesystems can reject invalid UTF-8 before the application sees the
// path. Unix OsString preservation is tested above without filesystem access.
#[cfg(target_os = "linux")]
#[test]
fn extraction_review_preserves_non_utf8_filesystem_paths() {
    use std::os::unix::ffi::OsStrExt;

    assert_extraction_review_preserves_native_paths(
        OsStr::from_bytes(b"archive-\xff.zip"),
        OsStr::from_bytes(b"archive-\xff-extracted"),
        OsStr::from_bytes(b"parent-\xfe"),
    );
}

fn assert_extraction_review_preserves_native_paths(
    archive_name: &OsStr,
    expected_name: &OsStr,
    parent_name: &OsStr,
) {
    let mut fixture = Fixture::new(b"entry.txt");
    let native_archive = fixture.directory.join(archive_name);
    fs::rename(&fixture.path, &native_archive).expect("create native filename fixture");
    fixture.path = native_archive;
    let mut workspace = ArchiveWorkspace {
        document: Some(fixture.document()),
        selected: Some(0),
        selected_entries: BTreeSet::from([0]),
        ..Default::default()
    };
    choose_extraction_parent(&mut workspace, ExtractionScope::Selected);
    let expected = fixture.directory.join(expected_name);
    assert_eq!(workspace.extraction.destination, expected);
    let _ = frame(&mut workspace);
    assert_eq!(
        workspace.extraction.destination, expected,
        "displaying the review never reconstructs its native name from lossy text"
    );

    let context = egui::Context::default();
    workspace.request_extraction_parent(ExtractionScope::Selected, ExtractionParent::Browse);
    let purpose = workspace
        .native_picker_request
        .take()
        .expect("change parent request");
    let (mut picker, result) = controlled_picker(workspace.generation, &context);
    picker.purpose = purpose;
    workspace.native_picker = Some(picker);
    let native_parent = fixture.directory.join(parent_name);
    fs::create_dir(&native_parent).expect("create native parent fixture");
    result
        .send(Some(native_parent.clone()))
        .expect("choose another native parent");
    workspace.poll_native_picker(&context);
    assert_eq!(
        workspace.extraction.destination,
        native_parent.join(expected.file_name().expect("original native name"))
    );
}

#[test]
fn prepared_views_search_full_names_and_include_implicit_directories() {
    let fixture = Fixture::new(b"outer/inner/Report.txt");
    let document = fixture.document();
    assert_eq!(
        document.folders.iter().collect::<Vec<_>>(),
        ["outer/", "outer/inner/"]
    );
    let cancel = CancellationToken::new();
    assert_eq!(
        document
            .filter("REPORT", Some("outer/"), &cancel)
            .expect("filter"),
        [0]
    );
    assert!(
        document
            .filter("report", Some("other/"), &cancel)
            .expect("other folder")
            .is_empty()
    );
    cancel.cancel();
    assert!(matches!(
        document.filter("", None, &cancel),
        Err(ArchiveError::Cancelled)
    ));
}

#[test]
fn outline_disclosures_search_and_flat_view_preserve_archive_identity() {
    let fixture = Fixture::new(b"outer/inner/Report.txt");
    let document = fixture.document();
    let cancel = CancellationToken::new();
    let rows = |query: &str, folder: Option<&str>, mode: ViewMode, expanded: &[&str]| {
        document
            .view_rows(
                query,
                folder,
                mode,
                &expanded.iter().map(|path| (*path).to_owned()).collect(),
                &cancel,
            )
            .expect("prepared view")
    };
    let collapsed = rows("", None, ViewMode::Outline, &[]);
    assert_eq!(collapsed.len(), 1);
    assert_eq!(row_full_path(&document, collapsed[0]), "outer/");
    let first_level = rows("", None, ViewMode::Outline, &["outer/"]);
    assert_eq!(first_level.len(), 2);
    assert_eq!(first_level[1].depth, 1);
    let expanded = rows("", None, ViewMode::Outline, &["outer/", "outer/inner/"]);
    assert_eq!(expanded.len(), 3);
    assert_eq!(row_key(&document, expanded[2]), RowKey::Entry(0));
    assert_eq!(expanded[2].depth, 2);
    assert_eq!(
        rows("REPORT", None, ViewMode::Outline, &[]),
        expanded,
        "search reveals the matching hierarchy without losing its entry id"
    );
    let flat = rows("", None, ViewMode::List, &[]);
    assert_eq!(flat.len(), 1);
    assert_eq!(row_key(&document, flat[0]), RowKey::Entry(0));
    assert_eq!(flat[0].depth, 0);
    assert_eq!(
        row_display_name(&document, flat[0], ViewMode::List),
        "outer/inner/Report.txt"
    );
    let within = rows("", Some("outer/"), ViewMode::Outline, &[]);
    assert_eq!(within.len(), 1);
    assert_eq!(row_full_path(&document, within[0]), "outer/inner/");
    assert_eq!(within[0].depth, 0);
}

#[test]
fn unrelated_outline_disclosure_preserves_primary_selection_and_prepared_preview() {
    let fixture = Fixture::new(b"placeholder.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Documents/Guide.txt", b"Guide"),
            (b"Photos/Color-study.png", b"Image fixture"),
            (b"Source/lib.rs", b"fn main() {}"),
        ]),
    )
    .expect("write separate archive branches");
    let document = fixture.document();
    let context = egui::Context::default();

    for selected in [0, 1] {
        let expanded = BTreeSet::from(["Documents/".into(), "Photos/".into()]);
        let rows = document
            .view_rows(
                "",
                None,
                ViewMode::Outline,
                &expanded,
                &CancellationToken::new(),
            )
            .expect("initial outline rows");
        let mut prepared = preview(selected);
        if selected == 1 {
            prepared.image = Some(Arc::new(egui::ColorImage::new(
                [1, 1],
                vec![egui::Color32::from_rgb(28, 100, 180)],
            )));
        }
        let (worker, incoming, _outgoing) = Worker::test_channels();
        let mut workspace = ArchiveWorkspace {
            worker: Some(worker),
            document: Some(document.clone()),
            rows,
            selected: Some(selected),
            selected_entries: BTreeSet::from([selected]),
            preview: Some(prepared),
            preview_show_image: selected == 1,
            expanded_folders: expanded.clone(),
            applied_expanded_folders: expanded,
            ..Default::default()
        };
        for expanded in [true, false] {
            workspace.toggle_folder("Source/".into(), &context);
            assert_eq!(
                workspace.selected,
                Some(selected),
                "changing another branch must retain the inspector's primary selection"
            );
            assert!(
                workspace.preview.is_some(),
                "a completed preview remains available while the layout job is pending"
            );
            let request = incoming.try_recv().expect("queued outline update");
            let result = match &request.task {
                Task::Filter {
                    document,
                    query,
                    folder,
                    mode,
                    expanded,
                    changed_only,
                    select: None,
                } => Completed::Filter {
                    rows: document
                        .view_rows_with(
                            query,
                            folder.as_deref(),
                            *mode,
                            expanded,
                            request.order.filter(*changed_only),
                            &request.cancel,
                        )
                        .expect("updated outline rows"),
                    query: query.clone(),
                    folder: folder.clone(),
                    mode: *mode,
                    expanded: expanded.clone(),
                    changed_only: *changed_only,
                    marked: None,
                },
                _ => panic!("an outline disclosure must only update the prepared view"),
            };
            workspace.apply(Reply {
                ticket: request.ticket,
                result: Ok(result),
            });
            assert_eq!(workspace.expanded_folders.contains("Source/"), expanded);
            assert_eq!(workspace.selected, Some(selected));
            assert_eq!(workspace.selected_entries, BTreeSet::from([selected]));
            assert!(workspace.rows.iter().any(|row| {
                row.entry.map(|index| document.snapshot.entries[index].id) == Some(selected)
            }));
            let retained = workspace
                .preview
                .as_ref()
                .expect("retained completed preview");
            assert_eq!(retained.preview.entry_id, selected);
            assert_eq!(retained.preview.bytes.as_slice(), b"hi");
            assert!(retained.preview.crc32_verified);
            assert_eq!(retained.image.is_some(), selected == 1);
            assert_eq!(workspace.preview_show_image, selected == 1);
        }
    }
}

#[test]
fn folder_totals_include_each_nested_payload_once_for_explicit_and_implicit_folders() {
    let fixture = Fixture::new(b"placeholder.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Root/", b""),
            (b"Root/first.txt", b"first"),
            (b"Root/Nested/data.bin", b"1234567"),
            (b"Root/Nested/second.txt", b"abc"),
            (b"Root/Sub/", b""),
            (b"Root/Sub/item.txt", b"four"),
            (b"Root/Sub/Deeper/item.bin", b"xy"),
            (b"Empty/", b""),
            (b"Empty children/Empty/", b""),
            (b"outside.txt", b"outside"),
        ]),
    )
    .expect("nested stored fixture");
    let document = fixture.document();
    assert_eq!(
        document.snapshot.entries[0].size, 0,
        "directory payload is not its contents size"
    );
    for (path, size, entries, subfolders) in [
        ("Root/", 21, 5, true),
        ("Root/Nested/", 10, 2, false),
        ("Root/Sub/", 6, 2, true),
        ("Root/Sub/Deeper/", 2, 1, false),
        ("Empty/", 0, 0, false),
        ("Empty children/", 0, 0, true),
    ] {
        let folder = document
            .folders
            .binary_search(path)
            .expect("prepared folder");
        assert_eq!(document.folder_has_subfolders(folder), subfolders, "{path}");
        assert_eq!(
            document.folder_totals[folder],
            FolderTotals {
                size,
                compressed_size: size,
                entries,
                ..FolderTotals::default()
            },
            "totals for {path}"
        );
    }
    let filtered = document
        .view_rows(
            "first",
            None,
            ViewMode::Outline,
            &BTreeSet::new(),
            &CancellationToken::new(),
        )
        .expect("search rows");
    assert_eq!(filtered.len(), 2);
    let root = filtered[0].folder.expect("ancestor folder row");
    assert_eq!(
        document.folder_totals[root].size, 21,
        "search does not relabel a full folder total as just the matching file"
    );
}

#[test]
fn status_distinguishes_visible_outline_rows_from_archive_records() {
    let fixture = Fixture::new(b"outer/inner/Report.txt");
    let document = fixture.document();
    let expanded = BTreeSet::from(["outer/".into(), "outer/inner/".into()]);
    let rows = document
        .view_rows(
            "",
            None,
            ViewMode::Outline,
            &expanded,
            &CancellationToken::new(),
        )
        .expect("outline rows");
    let ticket = Ticket {
        generation: 1,
        request: 1,
    };
    let mut workspace = ArchiveWorkspace {
        document: Some(document),
        current: Some(ticket),
        ..Default::default()
    };
    workspace.apply(Reply {
        ticket,
        result: Ok(Completed::Filter {
            rows,
            query: String::new(),
            folder: None,
            mode: ViewMode::Outline,
            expanded,
            changed_only: false,
            marked: None,
        }),
    });
    assert!(workspace.status.contains("3 visible rows"));
    assert!(workspace.status.contains("1 archive entry"));
    assert!(!workspace.status.contains("matching"));
    assert!(!workspace.status.contains("Search active"));
}

#[test]
fn ratio_column_reports_packed_size_instead_of_space_saved() {
    let fixture = Fixture::new(b"entry.txt");
    let mut entry = fixture.document().snapshot.entries[0].clone();
    assert_eq!(
        size_ratio(entry.size, entry.compressed_size),
        "100%",
        "stored entries preserve their full size"
    );
    entry.size = 106_398;
    entry.compressed_size = 106_056;
    assert_eq!(size_ratio(entry.size, entry.compressed_size), "99%");
    entry.size = 1_000;
    entry.compressed_size = 250;
    assert_eq!(size_ratio(entry.size, entry.compressed_size), "25%");
    entry.size = 0;
    assert_eq!(size_ratio(entry.size, entry.compressed_size), "—");
}

#[test]
fn modifier_and_range_selection_include_synthetic_folders_without_checkboxes() {
    let fixture = Fixture::new(b"outer/inner/Report.txt");
    let document = fixture.document();
    let expanded = BTreeSet::from(["outer/".into(), "outer/inner/".into()]);
    let rows = document
        .view_rows(
            "",
            None,
            ViewMode::Outline,
            &expanded,
            &CancellationToken::new(),
        )
        .expect("expanded rows");
    let mut workspace = ArchiveWorkspace {
        document: Some(document),
        rows,
        ..Default::default()
    };
    workspace.select_row(0, egui::Modifiers::NONE);
    assert_eq!(
        workspace.selected_folders,
        BTreeSet::from(["outer/".into()])
    );
    workspace.select_row(1, egui::Modifiers::COMMAND);
    assert_eq!(workspace.selection_count(), 2);
    workspace.select_row(1, egui::Modifiers::COMMAND);
    assert_eq!(
        workspace.selected_folders,
        BTreeSet::from(["outer/".into()])
    );
    workspace.select_row(2, egui::Modifiers::SHIFT);
    assert_eq!(
        workspace.selected_folders,
        BTreeSet::from(["outer/inner/".into()])
    );
    assert_eq!(workspace.selected_entries, BTreeSet::from([0]));
    assert_eq!(workspace.selected, Some(0));
    workspace.select_all_visible(&egui::Context::default());
    assert_eq!(workspace.selection_count(), 3);
    let incoming = hold_jobs(&mut workspace);
    choose_extraction_parent(&mut workspace, ExtractionScope::Selected);
    start_default_extraction(&mut workspace, &egui::Context::default());
    match incoming.try_recv().expect("selected extraction").task {
        Task::Extract {
            selection, folders, ..
        } => {
            assert_eq!(selection, ExtractionSelection::Entries(vec![0]));
            assert_eq!(
                folders,
                BTreeSet::from(["outer/".into(), "outer/inner/".into()])
            );
        }
        _ => panic!("selected extraction must reach the shared extraction worker"),
    }
}

fn frame(workspace: &mut ArchiveWorkspace) -> String {
    frame_at_size(workspace, egui::vec2(1100.0, 680.0))
}

fn frame_at_size(workspace: &mut ArchiveWorkspace, size: egui::Vec2) -> String {
    fn collect(shape: &egui::epaint::Shape, text: &mut String) {
        match shape {
            egui::epaint::Shape::Text(value) => {
                text.push_str(&value.galley.job.text);
                text.push('\n');
            }
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, text);
                }
            }
            _ => {}
        }
    }
    let context = egui::Context::default();
    configure_style(&context);
    let mut text = String::new();
    // A new egui Window uses an invisible sizing pass before it is painted.
    // Retain the Context across deterministic layout/animation frames, then
    // inspect only the settled frame rather than relying on an incidental Grid
    // multipass elsewhere in the workspace. No native display or sleep is needed.
    for frame_index in 0..3 {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                time: Some(f64::from(frame_index) * 0.1),
                ..Default::default()
            },
            |ui| workspace.show(ui),
        );
        text.clear();
        for shape in &output.shapes {
            collect(&shape.shape, &mut text);
        }
        // This harness inspects shapes without a GPU painter, so discard uploads.
        output.textures_delta.clear();
    }
    text
}

fn native_workspace_frame(
    context: &egui::Context,
    workspace: &mut ArchiveWorkspace,
    size: egui::Vec2,
    frame_index: u32,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    native_workspace_frame_with(
        context,
        workspace,
        size,
        frame_index,
        events,
        egui::Modifiers::NONE,
    )
}

/// A frame with `modifiers` held. egui keeps the held keys from the last
/// `ModifiersChanged` event, as the windowing layer reports them.
fn native_workspace_frame_with(
    context: &egui::Context,
    workspace: &mut ArchiveWorkspace,
    size: egui::Vec2,
    frame_index: u32,
    events: Vec<egui::Event>,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    let events = std::iter::once(egui::Event::ModifiersChanged(modifiers))
        .chain(events)
        .collect();
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: Some(f64::from(frame_index) * 0.1),
            events,
            ..Default::default()
        },
        |ui| workspace.show(ui),
    );
    output.textures_delta.clear();
    output
}

#[test]
fn double_click_requests_opening_the_clicked_file_after_the_first_click_previews_it() {
    let fixture = Fixture::new(b"double-click.txt");
    let document = fixture.document();
    let rows = document
        .view_rows(
            "",
            None,
            ViewMode::Outline,
            &BTreeSet::new(),
            &CancellationToken::new(),
        )
        .unwrap();
    let (worker, incoming, _outgoing) = Worker::test_channels();
    let mut workspace = ArchiveWorkspace {
        document: Some(document),
        rows,
        worker: Some(worker),
        ..Default::default()
    };
    let context = egui::Context::default();
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let (label, _) = painted_text_rect(&output, "double-click.txt").expect("archive row");
    let pos = label.center();
    for (frame_index, pressed) in [(1, true), (2, false), (3, true), (4, false)] {
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame_index,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        if frame_index == 2 {
            assert!(matches!(
                incoming.try_recv().unwrap().task,
                Task::Preview { entry: 0, .. }
            ));
        }
    }
    let activation = incoming
        .try_recv()
        .expect("double click submits an opening request");
    assert!(matches!(activation.task, Task::OpenFile { entry: 0, .. }));
    assert!(workspace.file_job_active());
    assert!(!workspace.native_picker_pending());
    let ticket = workspace.current;
    workspace.cancel();
    assert!(activation.cancel.is_cancelled());
    assert_eq!(workspace.current, ticket);
    assert!(!workspace.toolbar_state().can_open);
}

#[test]
fn archive_click_uses_the_modifier_at_pointer_release() {
    let fixture = Fixture::new(b"first.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"first.txt", b"first"), (b"second.txt", b"second")]),
    )
    .unwrap();
    let document = fixture.document();
    let rows = document
        .view_rows(
            "",
            None,
            ViewMode::Outline,
            &BTreeSet::new(),
            &CancellationToken::new(),
        )
        .unwrap();
    let mut workspace = ArchiveWorkspace {
        document: Some(document),
        rows,
        ..Default::default()
    };
    workspace.select_row(0, egui::Modifiers::NONE);

    let context = egui::Context::default();
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let pos = painted_text_rect(&output, "second.txt")
        .expect("second archive row")
        .0
        .center();
    let modifier = egui::Modifiers::CTRL;
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: modifier,
    };
    native_workspace_frame_with(
        &context,
        &mut workspace,
        size,
        1,
        vec![egui::Event::PointerMoved(pos), button(true)],
        modifier,
    );
    native_workspace_frame_with(
        &context,
        &mut workspace,
        size,
        2,
        vec![
            button(false),
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
        ],
        modifier,
    );
    assert_eq!(workspace.selected_entries, BTreeSet::from([0, 1]));
}

#[test]
fn right_click_selects_the_clicked_file_and_opens_it_from_its_menu() {
    let fixture = Fixture::new(b"initial.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"initial.txt", b"initial"), (b"target.txt", b"target")]),
    )
    .unwrap();
    let document = fixture.document();
    let rows = document
        .view_rows(
            "",
            None,
            ViewMode::Outline,
            &BTreeSet::new(),
            &CancellationToken::new(),
        )
        .unwrap();
    let (worker, incoming, _outgoing) = Worker::test_channels();
    let mut workspace = ArchiveWorkspace {
        document: Some(document),
        rows,
        worker: Some(worker),
        ..Default::default()
    };
    let context = egui::Context::default();
    workspace.select_row(0, egui::Modifiers::NONE);
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let (label, _) = painted_text_rect(&output, "target.txt").expect("second archive row");
    let output = click_workspace(
        &context,
        &mut workspace,
        size,
        label.center(),
        egui::PointerButton::Secondary,
        1,
    );
    assert!(
        painted_text_rect(
            &output,
            &crate::new_archive::platform_case("Open in Default App")
        )
        .is_some()
    );
    assert!(
        incoming.try_recv().is_err(),
        "showing the menu starts no worker job"
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        4,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(!egui::Popup::is_any_open(&context));
    // macOS keeps the selection for a dismissed menu, as Finder does; the
    // other platforms selected the clicked row when the menu opened.
    let after_escape = if cfg!(target_os = "macos") { 0 } else { 1 };
    assert_eq!(workspace.selected_entries, BTreeSet::from([after_escape]));
    let output = click_workspace(
        &context,
        &mut workspace,
        size,
        label.center(),
        egui::PointerButton::Secondary,
        5,
    );
    let (open, _) = painted_text_rect(
        &output,
        &crate::new_archive::platform_case("Open in Default App"),
    )
    .expect("reopened file menu");
    click_workspace(
        &context,
        &mut workspace,
        size,
        open.center(),
        egui::PointerButton::Primary,
        8,
    );
    assert_eq!(workspace.selected_entries, BTreeSet::from([1]));
    assert!(matches!(
        incoming.try_recv().expect("selected menu action").task,
        Task::OpenFile { entry: 1, .. }
    ));
}

fn click_workspace(
    context: &egui::Context,
    workspace: &mut ArchiveWorkspace,
    size: egui::Vec2,
    pos: egui::Pos2,
    button: egui::PointerButton,
    frame: u32,
) -> egui::FullOutput {
    for (offset, pressed) in [(0, true), (1, false)] {
        native_workspace_frame(
            context,
            workspace,
            size,
            frame + offset,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    // A newly opened egui popup uses a first pass to measure its contents.
    native_workspace_frame(context, workspace, size, frame + 2, vec![])
}

#[test]
fn right_click_on_a_selected_folder_keeps_the_group_for_delete() {
    let fixture = Fixture::new(b"initial.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"single.txt", b"single"), (b"nested/child.txt", b"child")]),
    )
    .unwrap();
    let document = fixture.document();
    let rows = document
        .view_rows(
            "",
            None,
            ViewMode::Outline,
            &BTreeSet::new(),
            &CancellationToken::new(),
        )
        .unwrap();
    let (worker, incoming, _outgoing) = Worker::test_channels();
    let mut workspace = ArchiveWorkspace {
        document: Some(document),
        rows,
        worker: Some(worker),
        ..Default::default()
    };
    let context = egui::Context::default();
    workspace.select_all_visible(&context);
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let (label, _) = painted_text_rect(&output, "nested").expect("folder row");
    let output = click_workspace(
        &context,
        &mut workspace,
        size,
        label.center(),
        egui::PointerButton::Secondary,
        1,
    );
    assert_eq!(workspace.selection_count(), 2);
    assert!(
        painted_text_rect(&output, &crate::new_archive::platform_case("Open Folder")).is_none()
    );
    let (delete, _) = painted_text_rect(
        &output,
        &crate::new_archive::platform_case("Delete Selected"),
    )
    .expect("group context menu");
    click_workspace(
        &context,
        &mut workspace,
        size,
        delete.center(),
        egui::PointerButton::Primary,
        4,
    );
    let Task::Edit {
        action: EditAction::Delete { ids, folders, .. },
        ..
    } = incoming.try_recv().expect("staged delete selection").task
    else {
        panic!("group menu must stage a deletion");
    };
    assert_eq!(ids, BTreeSet::from([0]));
    assert_eq!(folders, BTreeSet::from(["nested/".into()]));
}

/// Set or read the download mark with the system's own tools, so this test
/// does not share the core's implementation.
#[cfg(any(target_os = "macos", windows))]
mod download_mark {
    use std::path::Path;

    #[cfg(target_os = "macos")]
    pub fn set(path: &Path, value: &str) -> bool {
        std::process::Command::new("/usr/bin/xattr")
            .args(["-w", "com.apple.quarantine", value])
            .arg(path)
            .status()
            .is_ok_and(|status| status.success())
    }

    #[cfg(target_os = "macos")]
    pub fn get(path: &Path) -> Option<String> {
        let output = std::process::Command::new("/usr/bin/xattr")
            .args(["-p", "com.apple.quarantine"])
            .arg(path)
            .output()
            .ok()?;
        output.status.success().then(|| {
            String::from_utf8_lossy(&output.stdout)
                .trim_end()
                .to_owned()
        })
    }

    #[cfg(windows)]
    fn stream(path: &Path) -> std::path::PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(":Zone.Identifier");
        name.into()
    }

    #[cfg(windows)]
    pub fn set(path: &Path, value: &str) -> bool {
        std::fs::write(stream(path), value).is_ok()
    }

    #[cfg(windows)]
    pub fn get(path: &Path) -> Option<String> {
        std::fs::read_to_string(stream(path)).ok()
    }
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn a_temporary_open_copy_of_a_downloaded_archive_keeps_the_download_mark() {
    const MARK: &str = "0081;00000000;ArcForge test;";
    let fixture = Fixture::new(b"initial.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"docs/report.txt", b"report")]),
    )
    .unwrap();
    if !download_mark::set(&fixture.path, MARK) {
        eprintln!("skipped: the temporary file system cannot store the download mark");
        return;
    }
    let document = fixture.document();
    let session = ArchiveWorkspace::default().temporary.session().unwrap();
    let copy = open_file::prepare_in(
        &session,
        session.reserve(),
        &document.snapshot,
        0,
        Default::default(),
        &CancellationToken::new(),
    )
    .expect("open a copy of a marked archive's file");
    assert_eq!(download_mark::get(copy.path()).as_deref(), Some(MARK));
    assert_eq!(fs::read(copy.path()).unwrap(), b"report");
}

#[test]
fn temporary_open_copies_one_exact_file_and_keeps_its_bytes_for_the_session() {
    let fixture = Fixture::new(b"initial.txt");
    let payload = vec![b'x'; 300_000];
    let original = stored_zip_entries(&[
        (b"nested/-draft & notes.txt", b"duplicate name"),
        (b"nested/-draft & notes.txt", &payload),
        (b"nested/other.txt", b"do not extract"),
    ]);
    fs::write(&fixture.path, &original).unwrap();
    let document = fixture.document();
    let mut workspace = ArchiveWorkspace::default();
    let session = workspace.temporary.session().unwrap();
    let copy = open_file::prepare_in(
        &session,
        session.reserve(),
        &document.snapshot,
        1,
        Default::default(),
        &CancellationToken::new(),
    )
    .expect("stream a file larger than the preview limit");
    assert!(copy.path().is_absolute());
    assert!(copy.path().ends_with("nested/-draft & notes.txt"));
    assert!(copy.path().starts_with(session.path()));
    assert_eq!(fs::read(copy.path()).unwrap(), payload);
    assert!(!copy.path().with_file_name("other.txt").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(copy.path()).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let path = copy.path().to_path_buf();
    workspace.document = Some(document);
    workspace.temporary.adopt(copy, false);
    // An ordinary copy outlives its document, as before.
    workspace.close(&egui::Context::default());
    workspace.finish_temporary_work();
    assert!(workspace.document.is_none());
    assert_eq!(fs::read(&path).unwrap(), payload);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    drop(workspace);
    assert!(!path.exists());
}

#[test]
fn temporary_open_rejects_unsafe_names_cancelled_work_and_corrupt_payloads() {
    let fixture = Fixture::new(b"initial.txt");
    let mut bytes = stored_zip_entries(&[
        (b"../escaped.txt", b"unsafe"),
        (b"shortcut.LnK", b"shortcut"),
        (b".command", b"script"),
        (b"test.txt", b"correct payload"),
    ]);
    let payload = bytes
        .windows(b"correct payload".len())
        .position(|bytes| bytes == b"correct payload")
        .unwrap();
    bytes[payload] = b'C';
    fs::write(&fixture.path, &bytes).unwrap();
    let document = fixture.document();
    let cancel = CancellationToken::new();
    let session = ArchiveWorkspace::default().temporary.session().unwrap();
    let prepare = |id| {
        open_file::prepare_in(
            &session,
            session.reserve(),
            &document.snapshot,
            id,
            Default::default(),
            &cancel,
        )
    };
    assert!(matches!(
        prepare(0),
        Err(ArchiveError::UnsafeEntryPath { .. })
    ));
    for id in [1, 2] {
        assert!(matches!(prepare(id), Err(ArchiveError::Unsupported(_))));
    }
    assert!(matches!(prepare(3), Err(ArchiveError::InvalidArchive(_))));
    cancel.cancel();
    assert!(matches!(prepare(3), Err(ArchiveError::Cancelled)));
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
}

/// The first `expected` in the window.
pub(super) fn painted_text_rect(
    output: &egui::FullOutput,
    expected: &str,
) -> Option<(egui::Rect, egui::Rect)> {
    painted_text_rects(output, expected).into_iter().next()
}

/// The last `expected` in the window: a row of the list and not a menu
/// heading with the same name.
pub(super) fn painted_row_rect(
    output: &egui::FullOutput,
    expected: &str,
) -> Option<(egui::Rect, egui::Rect)> {
    painted_text_rects(output, expected).pop()
}

fn painted_text_rects(output: &egui::FullOutput, expected: &str) -> Vec<(egui::Rect, egui::Rect)> {
    fn find(
        shape: &egui::epaint::Shape,
        expected: &str,
        clip: egui::Rect,
        found: &mut Vec<(egui::Rect, egui::Rect)>,
    ) {
        match shape {
            egui::epaint::Shape::Text(text) if text.galley.job.text == expected => {
                found.push((text.galley.rect.translate(text.pos.to_vec2()), clip));
            }
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    find(shape, expected, clip, found);
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    for shape in &output.shapes {
        find(&shape.shape, expected, shape.clip_rect, &mut found);
    }
    found
}

#[test]
fn inspector_property_card_keeps_labels_and_values_visible_at_high_zoom() {
    fn find_text<'a>(shape: &'a egui::Shape, label: &str) -> Option<&'a egui::epaint::TextShape> {
        match shape {
            egui::Shape::Text(text) if text.galley.job.text == label => Some(text),
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find_text(shape, label)),
            _ => None,
        }
    }

    let rows = [
        ("Entries", "3".into()),
        ("Compressed", "267 bytes".into()),
        ("Path", "Documents/Привет/Guide.txt".into()),
    ];
    let context = egui::Context::default();
    configure_style(&context);
    let mut compressed_width = 0.0;
    let mut font_frame = context.run_ui(egui::RawInput::default(), |ui| {
        compressed_width = ui
            .painter()
            .layout_no_wrap(
                "Compressed".into(),
                typography::regular(METRICS.small),
                egui::Color32::WHITE,
            )
            .size()
            .x;
    });
    font_frame.textures_delta.clear();
    let just_wide_enough = compressed_width + 4.0;

    for width in [just_wide_enough, 60.0, 100.0, 360.0] {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 420.0),
                )),
                ..Default::default()
            },
            |ui| {
                macos_inspector_card(ui, &rows);
            },
        );
        output.textures_delta.clear();
        let painted = |label| {
            let (text, clip) = output
                .shapes
                .iter()
                .find_map(|shape| {
                    find_text(&shape.shape, label).map(|text| (text, shape.clip_rect))
                })
                .unwrap_or_else(|| panic!("{label:?} is missing at {width} points"));
            assert!(!text.galley.elided, "{label:?} is elided at {width} points");
            if width == just_wide_enough && label == "Compressed" {
                assert_eq!(
                    text.galley.rows.len(),
                    1,
                    "the caption fits inside the card at {width} points"
                );
            }
            let rect = text.galley.rect.translate(text.pos.to_vec2());
            assert!(
                clip.expand(1.0).contains_rect(rect),
                "{label:?} is clipped at {width} points: {rect:?}, {clip:?}"
            );
            rect
        };
        let mut previous_value = None::<egui::Rect>;
        for (name, value) in &rows {
            let label = painted(name);
            let value = painted(value);
            if width < 360.0 {
                assert!(
                    label.bottom() <= value.top(),
                    "{name}: {label:?}, {value:?}"
                );
                assert!((label.left() - value.left()).abs() < 1.0, "{name}");
            } else {
                assert!((label.center().y - value.center().y).abs() < 1.0, "{name}");
                assert!(label.right() < value.left(), "{name}: {label:?}, {value:?}");
            }
            if let Some(previous_value) = previous_value {
                assert!(previous_value.bottom() < label.top(), "{name}");
            }
            previous_value = Some(value);
        }
    }
}

#[test]
fn one_line_inspector_sizes_keep_the_nominal_property_row_height() {
    let rows = [
        ("Size", detailed_size(1_629)),
        ("Compressed", detailed_size(576)),
    ];
    let context = egui::Context::default();
    configure_style(&context);
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(316.0, 403.0),
            )),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(scale);
        let mut output = context.run_ui(input, |ui| {
            const ROW_HEIGHT: f32 = 22.0;
            assert_eq!(ui.ctx().pixels_per_point(), scale);
            let card = InspectorCardLayout::measure(ui, &rows);
            assert!(card.stacked_rows.is_none(), "scale {scale}");
            let card = card.show(ui, &rows, ROW_HEIGHT);
            assert_eq!(
                card.height(),
                ROW_HEIGHT * rows.len() as f32,
                "scale {scale}"
            );
        });
        output.textures_delta.clear();
    }
}

#[test]
fn windows_flat_properties_use_the_existing_inspector_margin_before_stacking() {
    let context = egui::Context::default();
    configure_style(&context);
    let rows = [
        ("Path", "Field Notes/Data".to_owned()),
        ("Extended attributes", "user.origin (7 bytes)".to_owned()),
        ("Size", "31 bytes".to_owned()),
    ];
    let mut output = context.run_ui(Default::default(), |ui| {
        let label = ui.painter().layout_no_wrap(
            rows[1].0.to_owned(),
            typography::regular(typography::INSPECTOR_BODY),
            egui::Color32::WHITE,
        );
        let width = label.size().x + ui.spacing().item_spacing.x + 7. * typography::INSPECTOR_BODY;
        ui.set_width(width + 4.);
        let card = InspectorCardLayout::measure_with_inset(ui, &rows, 0.);
        assert!(
            card.stacked_rows.is_none(),
            "the pane already supplies side margins"
        );
        assert_eq!(card.show(ui, &rows, 22.).height(), 66.);
        let narrow = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(160., 400.),
        )));
        assert!(
            InspectorCardLayout::measure_with_inset(&narrow, &rows, 0.)
                .stacked_rows
                .is_some()
        );
    });
    output.textures_delta.clear();
}

#[test]
fn inspector_volume_card_shows_each_exact_size_at_compact_width() {
    assert!(assert_volume_card_fits(180.0));
    for width in [245.0, 256.0, 264.0, 270.0, 296.0] {
        assert_volume_card_fits(width);
    }
    assert!(!assert_volume_card_fits(360.0));
}

fn assert_volume_card_fits(width: f32) -> bool {
    use arcforge_core::archive::FormatDetail;

    let details = [
        FormatDetail::list(
            "Volume files",
            vec![
                format!("1. Field.z01, {}", detailed_size(65_536)),
                format!("2. Field.z02, {}", detailed_size(65_512)),
                format!("3. Field.zip, {}", detailed_size(1_046)),
            ],
        ),
        FormatDetail::new("Size of all volumes", detailed_size(132_094)),
        FormatDetail::new("Opened from", "volume 1 (Field.z01)".into()),
    ];
    let rows = details
        .each_ref()
        .map(|detail| (detail.label, info_card_value(detail)));
    let context = egui::Context::default();
    configure_style(&context);
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 420.0),
            )),
            ..Default::default()
        },
        |ui| {
            macos_inspector_card(ui, &rows);
        },
    );
    output.textures_delta.clear();

    let painted = |expected: &str| {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text.replace('\u{a0}', " ") == expected => {
                Some((text, shape.clip_rect))
            }
            _ => None,
        })
    };
    // The font determines when a compact card stacks. A stacked list is one
    // multiline label. In two columns, each item has its own right-aligned label.
    let stacked = painted(&detail_display(&details[0])).is_some();
    let mut previous_bottom = f32::NEG_INFINITY;
    for detail in &details[..2] {
        let name = detail.label;
        let value = detail_display(detail);
        let (heading, clip) = painted(name).unwrap();
        let label = heading.galley.rect.translate(heading.pos.to_vec2());
        assert!(!heading.galley.elided && clip.expand(1.0).contains_rect(label));
        assert!(label.top() >= previous_bottom - 1.0);
        let items: Vec<_> = if stacked {
            vec![value.as_str()]
        } else {
            value.lines().collect()
        };
        for (index, item) in items.into_iter().enumerate() {
            let (text, clip) = painted(item).expect("all listed values must be present");
            let rect = text.galley.rect.translate(text.pos.to_vec2());
            assert!(!text.galley.elided, "{name} lost part of {item}");
            let lines: Vec<_> = text
                .galley
                .rows
                .iter()
                .map(|row| row.text().replace('\u{a0}', " "))
                .collect();
            for entry in item.lines() {
                let (_, count) = entry.rsplit_once(" (").unwrap();
                let parenthetical = format!("({count}");
                assert!(
                    lines.iter().any(|line| line.contains(&parenthetical)),
                    "at {width} points, keep {parenthetical} on one line: {lines:?}"
                );
            }
            if index == 0 {
                let separated = if stacked {
                    rect.top() > label.bottom()
                } else {
                    rect.left() > label.right()
                };
                assert!(
                    separated,
                    "at {width} points, {name} occupied {label:?} and {item} occupied {rect:?}"
                );
            }
            assert!(rect.top() >= previous_bottom - 1.0);
            previous_bottom = rect.bottom();
            assert!(clip.expand(1.0).contains_rect(rect), "{rect:?}, {clip:?}");
        }
    }
    stacked
}

#[test]
fn the_volume_card_only_groups_the_trailing_size() {
    let line = "1. Notes (123 bytes).z01, 64 KiB (65,536 bytes)";
    let files = arcforge_core::archive::FormatDetail::list("Volume files", vec![line.into()]);
    assert_eq!(
        info_card_value(&files),
        "1. Notes (123 bytes).z01, 64 KiB (65,536\u{a0}bytes)"
    );
    assert_eq!(detail_display(&files), line);
    let name = arcforge_core::archive::FormatDetail::new("Stored name", "Notes (123 bytes)".into());
    assert_eq!(info_card_value(&name), name.value);
}

#[test]
fn the_implementation_row_is_never_cut() {
    let value = provider_implementation("zip-rs").expect("the ZIP provider has a record");
    let rows = [("Implementation", value.clone())];
    let context = egui::Context::default();
    configure_style(&context);
    for width in (180..=320).step_by(4) {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width as f32, 200.0),
                )),
                ..Default::default()
            },
            |ui| {
                macos_inspector_card(ui, &rows);
            },
        );
        output.textures_delta.clear();
        let (text, clip) = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == value => {
                    Some((text, shape.clip_rect))
                }
                _ => None,
            })
            .expect("the value is painted");
        assert!(!text.galley.elided, "cut at {width} points");
        let rect = text.galley.rect.translate(text.pos.to_vec2());
        assert!(
            clip.expand(1.0).contains_rect(rect),
            "clipped at {width} points: {rect:?}, {clip:?}"
        );
    }
}

#[test]
fn inspector_property_card_keeps_exact_byte_counts_visible() {
    let rows = [
        (
            "Path",
            "A very long path in an archive/Documents/Photos".into(),
        ),
        ("Size", detailed_size(9_432_592)),
        ("Compressed", detailed_size(816_924)),
        ("Ratio", "100%".into()),
    ];
    let context = egui::Context::default();
    configure_style(&context);
    let mut compact_width = 0.0;
    let mut font_frame = context.run_ui(egui::RawInput::default(), |ui| {
        let text_width = |text: &str| {
            ui.painter()
                .layout_no_wrap(
                    text.into(),
                    typography::regular(typography::INSPECTOR_BODY),
                    egui::Color32::WHITE,
                )
                .size()
                .x
        };
        // The size in full fits beside Size, but loses its last word beside Compressed.
        compact_width = text_width("Compressed")
            + text_width(&rows[2].1)
            + ui.spacing().item_spacing.x
            + 2.0 * PROPERTY_CARD_INSET
            - 12.0;
    });

    font_frame.textures_delta.clear();
    for (width, compressed_lines) in [(compact_width, 2), (360.0, 1)] {
        let reserve = 80.0;
        let available = rows.len() as f32 * COMPACT_PROPERTY_ROW_HEIGHT + reserve + 110.0;
        let mut occupied = 0.0;
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, available),
                )),
                ..Default::default()
            },
            |ui| {
                let card = InspectorCardLayout::measure(ui, &rows);
                let split = card.split_preview(available, reserve, rows.len(), 80.0);
                occupied = split.preview + card.show(ui, &rows, split.row).height() + reserve;
            },
        );
        output.textures_delta.clear();
        let painted = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => {
                        Some((text, shape.clip_rect))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{label:?} is missing at {width} points"))
        };
        for ((name, value), expected_lines) in [(&rows[1], 1), (&rows[2], compressed_lines)] {
            let (label, _) = painted(name);
            let (value, clip) = painted(value);
            assert!(
                !value.galley.elided,
                "exact byte count elided at {width} points"
            );
            assert_eq!(value.galley.rows.len(), expected_lines, "{width} points");
            let rect = value.galley.rect.translate(value.pos.to_vec2());
            assert!(clip.expand(1.0).contains_rect(rect), "{rect:?}, {clip:?}");
            assert!(rect.left() > label.pos.x + label.galley.size().x);
        }
        assert_eq!(painted(&rows[0].1).0.galley.rows.len(), 1);
        assert!(
            occupied <= available + 0.1,
            "{occupied} exceeds {available}"
        );
    }
}

#[cfg(any(windows, target_os = "linux", target_os = "freebsd"))]
#[test]
fn tabbed_inspector_aligns_folder_and_staged_file_property_labels() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.select_row_key(
        &RowKey::Folder("Docs/".into()),
        egui::Modifiers::NONE,
        &context,
    );
    let size = egui::vec2(1280.0, 800.0);

    let check_properties = |workspace: &mut ArchiveWorkspace, frame, item| {
        let output = native_workspace_frame(&context, workspace, size, frame, vec![]);
        let (path, _) = painted_text_rect(&output, "Path").expect("Path property label");
        let (packed, _) =
            painted_text_rect(&output, "Compressed").expect("Compressed property label");
        assert!(
            (path.left() - packed.left()).abs() < 1.0,
            "{item} property labels should share a left edge: {path:?} versus {packed:?}"
        );
    };
    check_properties(&mut workspace, 1, "folder");

    workspace.copy_items(vec![RowKey::Entry(0)], "Archive".into(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().expect("opened test archive");
    assert!(workspace.selected_staged_item(document).is_some());
    check_properties(&mut workspace, 2, "staged copy");
}

#[cfg(target_os = "macos")]
#[test]
fn macos_inspector_places_preview_between_filename_and_properties() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().expect("opened test document");
    let hex_row = "00000000  46 69 78 74 75 72 65 20";
    let size = egui::vec2(1280.0, 800.0);
    let overview = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let (filename, _) = painted_text_rect(&overview, "guide.txt").expect("file heading");
    let (preview, clip) =
        painted_text_rect(&overview, "Fixture preview").expect("preview on the first tab");
    let (properties, _) = painted_text_rect(&overview, "Path").expect("file properties");
    assert!(filename.max.y <= preview.min.y && preview.max.y <= properties.min.y);
    assert!(clip.intersects(preview));
    assert!(painted_text_rect(&overview, hex_row).is_none());

    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(2), &context);
    let hex = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let (row, clip) = painted_text_rect(&hex, hex_row).expect("first eight bytes");
    assert!(clip.contains_rect(row));
    assert!(painted_text_rect(&hex, "00000008  70 72 65 76 69 65 77 0a").is_some());
    assert!(painted_text_rect(&hex, "Fixture preview").is_none());
    assert!(workspace.current.is_none());
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.id,
        document.snapshot.id
    );

    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(0), &context);
    let short = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1280.0, 440.0),
        3,
        vec![],
    );
    let (preview, preview_clip) =
        painted_text_rect(&short, "Fixture preview").expect("preview in a short window");
    assert!(preview_clip.intersects(preview));
    for property in ["Path", "Size", "Modified", "Attributes", "Ratio"] {
        if let Some((text, clip)) = painted_text_rect(&short, property)
            && text.min.x >= preview.min.x - 6.0
        {
            assert!(
                text.intersect(clip).min.y >= preview.max.y,
                "{property} overlaps preview"
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_binary_preview_opens_hex_from_the_overview() {
    let fixture = Fixture::new(b"archive.bin");
    fs::write(
        &fixture.path,
        stored_zip(b"archive.bin", &[0xff, 0x00, 0x80]),
    )
    .unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let hex_row = "00000000  ff 00 80";
    let size = egui::vec2(1280.0, 800.0);
    let overview = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let (button, clip) = painted_text_rect(&overview, "View in Hex")
        .expect("Hex action for the binary entry on the first tab");
    let (summary, area) = painted_text_rect(&overview, "Data verified · No visual preview")
        .expect("a missing renderer is separate from verifying the ZIP entry");
    assert!(area.contains_rect(summary));
    assert!(clip.contains_rect(button));
    assert!(painted_text_rect(&overview, hex_row).is_none());
    let hex = click_workspace(
        &context,
        &mut workspace,
        size,
        button.center(),
        egui::PointerButton::Primary,
        2,
    );
    assert_eq!(workspace.toolbar_state().inspector_tab, 2);
    assert!(painted_text_rect(&hex, hex_row).is_some());
    assert_eq!(workspace.selected, Some(0));
    assert!(workspace.current.is_none(), "Hex reuses the checked bytes");
}

#[test]
fn desktop_previews_a_complete_entry_at_the_25_mib_limit() {
    const SIZE: usize = 25 * 1024 * 1024;
    let fixture = Fixture::new(b"large.bin");
    let mut payload = vec![0xff; SIZE];
    payload[SIZE - 16..].copy_from_slice(b"verified payload");
    fs::write(&fixture.path, stored_zip(b"large.bin", &payload)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);

    let preview = workspace.preview.as_ref().expect("preview at the limit");
    assert_eq!(preview.preview.bytes.len(), SIZE);
    assert!(preview.preview.crc32_verified);
    assert_eq!(preview.hex_row_count(), SIZE / 16);
    let last = preview.hex_row(preview.hex_row_count() - 1);
    assert!(last.starts_with("018ffff0  "));
    assert!(last.ends_with("verified payload"));
}

#[test]
fn desktop_close_shortcut_asks_before_discarding_staged_changes() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Nix);
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let before = fs::read(&fixture.path).unwrap();
    let close_key = |pressed, modifiers| egui::Event::Key {
        key: egui::Key::W,
        physical_key: Some(egui::Key::W),
        pressed,
        repeat: false,
        modifiers,
    };
    let size = egui::vec2(1024.0, 768.0);
    let ctrl = egui::Modifiers::COMMAND | egui::Modifiers::CTRL;
    let shifted = ctrl | egui::Modifiers::SHIFT;
    workspace.show_search = true;
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        0,
        vec![close_key(true, shifted), close_key(false, shifted)],
    );
    assert!(workspace.transition.is_none());
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        1,
        vec![close_key(true, ctrl)],
    );
    assert!(
        workspace
            .transition
            .as_ref()
            .and_then(PendingTransition::prompt)
            .is_some(),
        "Ctrl+W must ask before closing an edited archive"
    );
    workspace.answer_transition(Decision::Cancel, &context);
    assert!(workspace.has_staged_edits());
    assert!(workspace.toolbar_state().search_visible);
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
    // egui determines repeats from the held key, not the raw repeat flag.
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        2,
        vec![close_key(true, ctrl)],
    );
    assert!(workspace.transition.is_none());

    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        3,
        vec![close_key(false, ctrl), close_key(true, ctrl)],
    );
    assert!(workspace.document.is_none());
    assert!(!workspace.toolbar_state().search_visible);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        4,
        vec![egui::Event::Key {
            key: egui::Key::F,
            physical_key: Some(egui::Key::F),
            pressed: true,
            repeat: false,
            modifiers: ctrl,
        }],
    );
    assert!(!workspace.toolbar_state().search_visible);
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
}

#[test]
fn desktop_menu_bar_opens_from_f10_and_heading_access_keys() {
    use egui::{Event, Key, Modifiers};

    let new_archive = crate::new_archive::platform_case("New Archive…");
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Nix);
    configure_style(&context);
    let mut workspace = ArchiveWorkspace::new(None);
    let key = |key, modifiers, pressed| Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers,
    };
    let tap = |code, modifiers| vec![key(code, modifiers, true), key(code, modifiers, false)];
    let render = |workspace: &mut ArchiveWorkspace, events| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(980.0, 670.0),
            )),
            events,
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| workspace.show_desktop_menu_bar(ui));
        output.textures_delta.clear();
        output
    };
    // A keyboard-opened egui popup measures itself before painting.
    let settle = |workspace: &mut ArchiveWorkspace| {
        render(workspace, vec![]);
        render(workspace, vec![])
    };
    let headings = render(&mut workspace, vec![]);
    let (help, _) = painted_text_rect(&headings, "Help").expect("Help heading");
    render(&mut workspace, vec![Event::PointerMoved(help.center())]);

    let shifted = render(&mut workspace, tap(Key::F10, Modifiers::SHIFT));
    assert!(painted_text_rect(&shifted, &new_archive).is_none());
    assert!(context.input(|input| {
        input
            .events
            .contains(&key(Key::F10, Modifiers::SHIFT, true))
    }));

    render(&mut workspace, tap(Key::F10, Modifiers::NONE));
    assert!(egui::Popup::is_any_open(&context));
    let file = settle(&mut workspace);
    assert!(painted_text_rect(&file, &new_archive).is_some());
    assert!(painted_text_rect(&file, "ArcForge Help").is_none());
    assert!(painted_text_rect(&file, "Ctrl+O").is_some());

    render(&mut workspace, tap(Key::ArrowDown, Modifiers::NONE));
    settle(&mut workspace);
    render(&mut workspace, tap(Key::ArrowRight, Modifiers::NONE));
    let edit = settle(&mut workspace);
    assert!(painted_text_rect(&edit, "Undo").is_some());
    assert!(painted_text_rect(&edit, "Ctrl+F").is_some());

    render(
        &mut workspace,
        vec![
            key(Key::V, Modifiers::ALT, true),
            Event::Text("v".into()),
            key(Key::V, Modifiers::ALT, false),
        ],
    );
    assert!(!context.input(|input| input.events.contains(&Event::Text("v".into()))));
    let view = settle(&mut workspace);
    assert!(painted_text_rect(&view, &crate::new_archive::platform_case("Files Pane")).is_some());
    assert!(painted_text_rect(&view, "Ctrl+2").is_some());
    assert!(painted_text_rect(&view, &new_archive).is_none());

    render(&mut workspace, tap(Key::F10, Modifiers::NONE));
    assert!(!egui::Popup::is_any_open(&context));
    assert!(context.memory(|memory| memory.focused()).is_none());

    let fixture = Fixture::new(b"rename-me.txt");
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.selected_entries = BTreeSet::from([0]);
    workspace.selected = Some(0);
    workspace.begin_inline_rename(&context);
    assert!(workspace.inline_rename.is_some());
    render(&mut workspace, tap(Key::F10, Modifiers::NONE));
    assert!(!egui::Popup::is_any_open(&context));
}

#[cfg(target_os = "linux")]
#[test]
fn the_linux_settings_access_key_reaches_the_command_in_a_compact_window() {
    use egui::{Key, Modifiers};

    let (heading, title) = if crate::kdialog::on_plasma() {
        (Key::S, "Configure ArcForge…")
    } else {
        (Key::E, "Preferences…")
    };
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Nix);
    configure_style(&context);
    let mut workspace = ArchiveWorkspace::new(None);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(375.0, 275.0));
    let mut render = |events| {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| workspace.show_desktop_menu_bar(ui),
        );
        output.textures_delta.clear();
        output
    };
    render(vec![]);
    render(archive_key(heading, Modifiers::ALT));
    render(vec![]);
    render(archive_key(Key::ArrowUp, Modifiers::NONE));
    assert!((0..4).any(|_| {
        painted_text_rect(&render(vec![]), title)
            .is_some_and(|(text, clip)| screen.intersect(clip).contains_rect(text))
    }));
    render(archive_key(Key::Enter, Modifiers::NONE));
    assert!(workspace.form_window_open(FormWindow::Settings));
    assert!(!egui::Popup::is_any_open(&context));
}

#[test]
fn compact_application_file_menu_reaches_the_last_command_with_mouse_and_keyboard() {
    use std::cell::Cell;

    use egui::{Event, Key, Modifiers, PointerButton};

    let new_archive = crate::new_archive::platform_case("New Archive…");
    let last = if cfg!(windows) { "Exit" } else { "Quit" };
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Nix);
    configure_style(&context);
    let mut workspace = ArchiveWorkspace::new(None);
    workspace.set_managed_windows();
    // A 900 × 660 desktop window leaves this many logical points at 2.4× app zoom.
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(375.0, 275.0));
    let remaining_wheel_delta = Cell::new(0.0);
    let render = |workspace: &mut ArchiveWorkspace, events| {
        let remaining_wheel_delta = remaining_wheel_delta.take();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                if remaining_wheel_delta != 0.0 {
                    ui.input_mut(|input| input.smooth_scroll_delta.y = remaining_wheel_delta);
                }
                workspace.show_desktop_menu_bar(ui);
            },
        );
        output.textures_delta.clear();
        output
    };
    let visible = |output: &egui::FullOutput, title| {
        painted_text_rect(output, title)
            .filter(|(text, clip)| screen.intersect(*clip).contains_rect(*text))
            .map(|(text, _)| text.center())
    };
    render(&mut workspace, vec![]);
    render(
        &mut workspace,
        vec![Event::Key {
            key: Key::F,
            physical_key: Some(Key::F),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::ALT,
        }],
    );
    let initial = render(&mut workspace, vec![]);
    let pointer = visible(&initial, &new_archive).expect("first File command");
    assert!(visible(&initial, last).is_none());

    render(&mut workspace, vec![Event::PointerMoved(pointer)]);
    render(
        &mut workspace,
        vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -900.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Trackpad,
        }],
    );
    // Let egui apply the trackpad delta before clicking the settled row.
    for _ in 0..12 {
        render(&mut workspace, vec![]);
    }
    let scrolled = render(&mut workspace, vec![]);
    let position = visible(&scrolled, last).expect("scrolling reveals the final command");
    render(&mut workspace, vec![Event::PointerMoved(position)]);
    for pressed in [true, false] {
        render(
            &mut workspace,
            vec![Event::PointerButton {
                pos: position,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    assert!(workspace.take_quit_request());
    assert!(!egui::Popup::is_any_open(&context));

    let mut workspace = ArchiveWorkspace::new(None);
    workspace.set_managed_windows();
    let tap = |key| {
        [true, false]
            .into_iter()
            .map(|pressed| Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .collect()
    };
    // The input layer can deliver a little of the preceding wheel motion
    // while reopening File under the stationary pointer.
    remaining_wheel_delta.set(-4.0);
    render(&mut workspace, tap(Key::F10));
    let reopened = render(&mut workspace, vec![]);
    assert!(visible(&reopened, &new_archive).is_some());
    assert!(visible(&reopened, last).is_none());

    // Up from the File heading wraps to the last enabled command and reveals it.
    render(&mut workspace, tap(Key::ArrowUp));
    assert!((0..4).any(|_| visible(&render(&mut workspace, vec![]), last).is_some()));
    render(&mut workspace, tap(Key::ArrowRight));
    assert!((0..4).any(|_| visible(&render(&mut workspace, vec![]), "Undo").is_some()));
    render(&mut workspace, tap(Key::ArrowLeft));
    render(&mut workspace, vec![]);
    let restored = render(&mut workspace, vec![]);
    assert!(visible(&restored, &new_archive).is_some());
    assert!(visible(&restored, last).is_none());
    render(&mut workspace, tap(Key::ArrowUp));
    assert!((0..4).any(|_| visible(&render(&mut workspace, vec![]), last).is_some()));
    render(&mut workspace, tap(Key::Enter));
    assert!(workspace.take_quit_request());
    assert!(!egui::Popup::is_any_open(&context));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_missing_recent_waits_for_the_staged_filter() {
    let source = Fixture::new(b"first.txt");
    let context = egui::Context::default();
    let (mut workspace, _) =
        workspace_with_native_alerts(&source, &context, NativeAlertAnswer::Cancel);
    let path = source.directory.join("absent.zip");
    workspace.recent_archives.push(path.clone());
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    assert!(workspace.show_changes && !workspace.applied_show_changes);
    workspace.open_recent_archive(path, &context);
    finish_job(&mut workspace);
    assert!(workspace.native_alert_pending());
    workspace.service_missing_recent(&NoNativeParent, &context);
    assert!(workspace.applied_show_changes && workspace.show_changes);
    assert_eq!(workspace.rows.len(), 1);
    assert_eq!(workspace.rows[0].entry, Some(0));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_missing_recent_waits_for_the_preview() {
    let source = Fixture::new(b"first.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&source, &context);
    let path = source.directory.join("absent.zip");
    workspace.recent_archives.push(path.clone());
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    assert!(workspace.current.is_some());
    workspace.open_recent_archive(path, &context);
    finish_job(&mut workspace);
    assert!(workspace.native_alert_pending());
    workspace.answer_missing_recent(NativeAlertAnswer::Cancel, &context);
    assert!(workspace.preview.is_some());
    assert_eq!(workspace.selected, Some(0));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_missing_recent_in_another_window_goes_to_its_owner_first() {
    let source = Fixture::new(b"first.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&source, &context);
    let path = source.directory.join("absent.zip");
    workspace.set_managed_windows();
    workspace.recent_archives.push(path.clone());
    workspace.open_recent_archive(path.clone(), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.take_window_open_request().as_ref(), Some(&path));
    assert!(workspace.finish_window_open_request(&path));
    assert!(!workspace.native_alert_pending());
    assert_eq!(entry_name(&workspace, 0), "first.txt");
    workspace.open_recent_archive(path.clone(), &context);
    assert_eq!(workspace.take_window_open_request().as_ref(), Some(&path));
    workspace.open_window_request(path.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.native_alert_pending());
    workspace.answer_missing_recent(NativeAlertAnswer::Cancel, &context);
    workspace.open_recent_archive(path.clone(), &context);
    assert_eq!(workspace.take_window_open_request().as_ref(), Some(&path));
    assert!(workspace.next_generation());
    workspace.open_window_request(path, &context);
    finish_job(&mut workspace);
    assert!(!workspace.native_alert_pending());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_missing_recent_does_not_replace_the_current_document_or_ask_to_discard_edits() {
    let source = Fixture::new(b"first.txt");
    let other = Fixture::new(b"second.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&source, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let bytes = workspace.preview.as_ref().unwrap().preview.bytes.clone();
    let old = other.directory.join(source.path.file_name().unwrap());
    assert_ne!(source.path, old);
    fs::remove_file(&other.path).unwrap();
    workspace.recent_archives.push(old.clone());
    let recents = workspace.recent_archives.clone();
    let original = workspace.document.clone().unwrap();
    workspace.open_recent_archive(old, &context);
    finish_job(&mut workspace);
    assert!(
        workspace
            .document
            .as_ref()
            .is_some_and(|d| Arc::ptr_eq(d, &original))
    );
    assert_eq!(workspace.selected, Some(0));
    assert!(Arc::ptr_eq(
        &bytes,
        &workspace.preview.as_ref().unwrap().preview.bytes
    ));
    assert_eq!(workspace.recent_archives, recents);
    assert!(workspace.native_alert_pending());
    assert!(workspace.transition.is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_missing_recent_answers_are_scoped_to_the_chosen_path_and_keep_edits() {
    let source = Fixture::new(b"first.txt");
    let other = Fixture::new(b"second.txt");
    fs::remove_file(&other.path).unwrap();
    let context = egui::Context::default();
    for answer in [
        NativeAlertAnswer::Action(0),
        NativeAlertAnswer::Action(1),
        NativeAlertAnswer::Cancel,
    ] {
        let (mut workspace, alerts) =
            workspace_with_native_alerts(&source, &context, answer.clone());
        workspace.recent_archives.push(other.path.clone());
        let mut expected = workspace.recent_archives.clone();
        let generation = workspace.generation;
        workspace.open_recent_archive(other.path.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.transition.is_none());
        assert!(workspace.hold_window_close());
        workspace.service_missing_recent(&NoNativeParent, &context);
        let asked = alerts.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].actions[0].label, "Locate…");
        assert_eq!(asked[0].actions[1].label, "Remove from Recents");
        assert!(asked[0].detail.contains(&native_path::display(&other.path)));
        if matches!(answer, NativeAlertAnswer::Action(0)) {
            let purpose = workspace.native_picker_request.take().unwrap();
            assert!(matches!(purpose, NativePickerPurpose::OpenArchive));
            let (mut picker, send) = controlled_picker(generation, &context);
            picker.purpose = purpose;
            workspace.native_picker = Some(picker);
            send.send(None).unwrap();
            workspace.poll_native_picker(&context);
        } else {
            assert!(workspace.native_picker_request.is_none());
        }
        if matches!(answer, NativeAlertAnswer::Action(1)) {
            expected.retain(|path| path != &other.path);
        }
        assert_eq!(workspace.recent_archives, expected);
        assert_eq!(workspace.generation, generation);
        assert_eq!(entry_name(&workspace, 0), "memo.txt");
        assert!(workspace.has_staged_edits());
        assert!(workspace.transition.is_none());
        assert!(!workspace.native_alert_pending());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_missing_recent_replaced_before_the_check_finishes_is_not_offered() {
    let source = Fixture::new(b"first.txt");
    let other = Fixture::new(b"second.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&source, &context);
    workspace.recent_archives.push(other.path.clone());
    workspace.open_recent_archive(other.path.clone(), &context);
    workspace.change_recent_archives(RecentArchiveChange::Removed(other.path.clone()), &context);
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 0), "first.txt");
    assert!(!workspace.native_alert_pending());
    workspace.recent_archives.push(other.path.clone());
    workspace.open_recent_archive(other.path.clone(), &context);
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 0), "second.txt");
    assert!(!workspace.native_alert_pending());
}

#[test]
fn recent_archives_from_two_windows_are_present_on_the_next_launch() {
    let first = Fixture::new(b"first.txt");
    let second = Fixture::new(b"second.txt");
    let settings = first.directory.join("settings.json");
    let context = egui::Context::default();
    let mut first_window = ArchiveWorkspace::default();
    let mut second_window = ArchiveWorkspace::default();
    first_window.load_settings(settings.clone(), &context);
    second_window.load_settings(settings.clone(), &context);

    first_window.open(first.path.clone(), &context);
    finish_job(&mut first_window);
    first_window.poll_background(&context);
    drop(first_window);

    second_window.open(second.path.clone(), &context);
    finish_job(&mut second_window);
    second_window.poll_background(&context);
    drop(second_window);

    let mut reopened = ArchiveWorkspace::default();
    reopened.load_settings(settings, &context);
    assert_eq!(
        reopened.recent_archives,
        [second.path.clone(), first.path.clone()]
    );
    assert_ne!(
        reopened.recent_archive_name(&first.path),
        reopened.recent_archive_name(&second.path)
    );

    let settings = first.directory.join("settings.json");
    reopened.run_menu_command(
        MenuCommand::RecentArchive(RecentArchiveChange::Removed(first.path.clone())),
        &context,
    );
    drop(reopened);

    let mut after_remove = ArchiveWorkspace::default();
    after_remove.load_settings(settings.clone(), &context);
    assert_eq!(
        after_remove.recent_archives,
        std::slice::from_ref(&second.path)
    );
    after_remove.run_menu_command(
        MenuCommand::RecentArchive(RecentArchiveChange::Cleared),
        &context,
    );
    drop(after_remove);

    let mut after_clear = ArchiveWorkspace::default();
    after_clear.load_settings(settings, &context);
    assert!(after_clear.recent_archives.is_empty());
}

#[test]
fn compact_application_recent_submenu_reveals_the_keyboard_target() {
    use egui::{Event, Key, Modifiers};

    let fixture = Fixture::new(b"guide.txt");
    let archive_name = fixture.path.file_name().unwrap().to_str().unwrap();
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Nix);
    configure_style(&context);
    let mut workspace = ArchiveWorkspace::new(None);
    workspace.recent_archives = (1..12)
        .map(|index| fixture.path.with_file_name(format!("Previous {index}.zip")))
        .chain(std::iter::once(fixture.path.clone()))
        .collect();

    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(375.0, 245.0));
    let render = |workspace: &mut ArchiveWorkspace, key: Option<Key>| {
        let events = key.map_or_else(Vec::new, |key| {
            [true, false]
                .into_iter()
                .map(|pressed| Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .collect()
        });
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| workspace.show_desktop_menu_bar(ui),
        );
        output.textures_delta.clear();
        output
    };
    let visible = |output: &egui::FullOutput, title| {
        painted_text_rect(output, title)
            .is_some_and(|(text, clip)| screen.intersect(clip).contains_rect(text))
    };
    render(&mut workspace, None);
    for key in [
        Key::F10,
        Key::ArrowDown,
        Key::ArrowDown,
        Key::ArrowDown,
        Key::ArrowDown,
        Key::ArrowRight,
    ] {
        render(&mut workspace, Some(key));
        render(&mut workspace, None);
        render(&mut workspace, None);
    }
    let opened = render(&mut workspace, None);
    assert!(visible(&opened, "Previous 1.zip"));
    assert!(!visible(&opened, archive_name));

    // Wrap past Clear Recent Archives and Remove from Recents to the oldest
    // archive. The keyboard target scrolls into the visible menu.
    for _ in 0..3 {
        render(&mut workspace, Some(Key::ArrowUp));
        render(&mut workspace, None);
    }
    assert!((0..4).any(|_| visible(&render(&mut workspace, None), archive_name)));
    render(&mut workspace, Some(Key::Enter));
    finish_job(&mut workspace);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        fixture.path
    );
    assert!(!egui::Popup::is_any_open(&context));
}

#[test]
fn windows_f10_after_a_native_row_menu_does_not_depend_on_receiving_its_key_up() {
    use egui::{Key, Modifiers};
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::new(None);
    workspace.windows_workspace = true;
    workspace.set_native_context_menus(true);
    let frame = |workspace: &mut ArchiveWorkspace, modifiers| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(920.0, 610.0),
            )),
            events: vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Key {
                    key: Key::F10,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
            ],
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| {
            workspace.show_windows_title_bar(ui, 32.0, 144.0);
            if workspace.keyboard_context_menu_pressed(&context) {
                workspace.open_context_menu(workspace.background_menu(), egui::Pos2::ZERO);
            }
        });
        output.textures_delta.clear();
    };
    frame(&mut workspace, Modifiers::SHIFT);
    assert!(workspace.take_context_menu().is_some());
    // Windows handled the key release while the modal popup owned input.
    workspace.answer_context_menu(None, &context);
    frame(&mut workspace, Modifiers::NONE);
    assert_eq!(
        context.memory(|m| m.focused()),
        Some(workspace.menu_headings[0])
    );
}

#[test]
fn windows_search_announces_the_settled_count_without_reading_every_keystroke() {
    use egui::accesskit::{Live, Role};
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    workspace.dispatch_command(WorkspaceCommand::FocusSearch, &context);
    // The Windows caption owns the edit. On a Mac test host, suppress the
    // fallback toolbar so a second edit cannot consume the same text event.
    workspace.set_native_toolbar_attached(cfg!(target_os = "macos"));
    let frame = |workspace: &mut ArchiveWorkspace, time, input: &str| {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1024., 720.),
                )),
                time: Some(time),
                events: if input.is_empty() {
                    vec![]
                } else {
                    vec![egui::Event::Text(input.into())]
                },
                ..Default::default()
            },
            |ui| {
                workspace.show_windows_title_bar(ui, 32., 144.);
                workspace.show(ui);
            },
        );
        output.textures_delta.clear();
        let tree = output.platform_output.accesskit_update.unwrap();
        tree.nodes
            .into_iter()
            .filter(|(_, node)| {
                matches!(node.role(), Role::Status | Role::Alert) && !node.is_hidden()
            })
            .map(|(_, node)| (node.label().unwrap_or_default().to_owned(), node.live()))
            .collect::<Vec<_>>()
    };
    frame(&mut workspace, 0.0, "");
    for (time, text) in [(0.1, "m"), (0.25, "is"), (0.4, "sing")] {
        let typing = frame(&mut workspace, time, text);
        finish_job(&mut workspace);
        assert!(workspace.rows.is_empty());
        let count = frame(&mut workspace, time + 0.05, "");
        assert_eq!(count, vec![(view_status(0, 1, true), None)]);
        assert!(
            typing.iter().all(|(_, priority)| priority.is_none()),
            "{typing:?}"
        );
    }
    assert_eq!(workspace.query, "missing");
    assert_eq!(
        frame(&mut workspace, 0.8, ""),
        vec![(view_status(0, 1, true), Some(Live::Polite))]
    );
    frame(&mut workspace, 0.9, ".");
    finish_job(&mut workspace);
    workspace.report_native_picker_failure("Picker unavailable");
    let failure = frame(&mut workspace, 0.95, "");
    assert_eq!(failure.len(), 1);
    assert_eq!(failure[0].1, Some(Live::Assertive));
    assert!(failure[0].0.contains("Picker unavailable"));
}

#[test]
fn windows_caption_search_keeps_the_control_height_below_the_frame() {
    let context = egui::Context::default();
    configure_style(&context);
    context.set_theme(egui::Theme::Light);
    let mut workspace = ArchiveWorkspace::new(None);
    workspace.windows_workspace = true;
    workspace.set_native_context_menus(true);
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1024., 614.),
            )),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(scale);
        let mut output = context.run_ui(input, |ui| {
            workspace.show_windows_title_bar(ui, 48., 144.);
        });
        output.textures_delta.clear();
        let field = context
            .read_response(egui::Id::unique("archive_search"))
            .expect("search in the title")
            .rect;
        let bounds = workspace.caption_search.unwrap();
        assert_eq!((bounds.top() * scale).round(), scale.round(), "{scale}x");
        assert!(bounds.top() <= field.top() && field.bottom() <= bounds.bottom());
        assert!(
            field.height() * scale >= (31. * scale).floor(),
            "at {scale}x the caption field is {field:?}"
        );
        assert!(((field.center().y - 24.5) * scale).abs() <= 0.51);
    }
}

#[test]
fn windows_text_size_moves_a_tall_search_field_below_the_caption() {
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = ArchiveWorkspace::new(None);
    workspace.windows_workspace = true;
    workspace.set_native_context_menus(true);
    let draw = |workspace: &mut ArchiveWorkspace| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1024., 720.),
            )),
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| {
            workspace.show_windows_title_bar(ui, 32., 144.);
        });
        output.textures_delta.clear();
        workspace.caption_search
    };
    assert!(draw(&mut workspace).is_some());
    context.all_styles_mut(|s| {
        s.text_styles
            .insert(egui::TextStyle::Body, typography::regular(30.));
    });
    assert!(draw(&mut workspace).is_none());
    assert_eq!(context.zoom_factor(), 1.);
}

#[test]
fn windows_title_band_keeps_the_menu_title_and_caption_area_separate() {
    let new_archive = crate::new_archive::platform_case("New Archive…");
    let context = egui::Context::default();
    context.enable_accesskit();
    configure_style(&context);
    let mut workspace = ArchiveWorkspace::new(None);
    workspace.set_native_context_menus(true);
    let title = workspace.portable_window_title();
    let render = |workspace: &mut ArchiveWorkspace, width, events| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 420.0),
            )),
            events,
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| {
            workspace.show_windows_title_bar(ui, 32.0, 144.0);
        });
        output.textures_delta.clear();
        output
    };
    for (width, label) in [(980.0, "File"), (280.0, "Menu")] {
        let output = render(&mut workspace, width, vec![]);
        let (menu, clip) = painted_text_rect(&output, label).expect("first menu label");
        assert!(clip.contains_rect(menu));
        let (caption, clip) = painted_text_rect(&output, &title).expect("centered title");
        assert!(caption.right() < width - 144.0);
        assert!(menu.right() < caption.left());
        assert!((menu.center().y - caption.center().y).abs() < 2.0);
        assert!(clip.contains_rect(caption));
    }
    let context_key = |pressed| egui::Event::Key {
        key: egui::Key::F10,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::SHIFT,
    };
    render(&mut workspace, 980.0, vec![context_key(true)]);
    assert!(
        context.input(|input| input.events.contains(&context_key(true))),
        "Windows title bar consumed the archive context-menu shortcut"
    );
    assert!(context.memory(|memory| memory.focused()).is_none());
    render(&mut workspace, 980.0, vec![context_key(false)]);

    render(
        &mut workspace,
        980.0,
        vec![egui::Event::Key {
            key: egui::Key::F,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::ALT,
        }],
    );
    let request = workspace
        .take_context_menu()
        .expect("Alt+F should request a native menu");
    let MenuEntry::Submenu { entries, .. } = &request.entries[0] else {
        panic!("Windows needs the sibling menus for a single tracking session");
    };
    assert!(
        matches!(entries.first(), Some(MenuEntry::Item { title, .. }) if *title == new_archive)
    );
    assert_eq!(request.anchor.y, 32.0);
    let (active, bounds) = workspace.windows_menu_heading().unwrap();
    assert_eq!(active, 0);
    assert_eq!(bounds.len(), request.entries.len());
    assert_eq!(bounds[active].left_bottom(), request.anchor);
    workspace.set_windows_open_heading(Some(1));
    let menu = render(&mut workspace, 980.0, vec![]);
    let update = menu.platform_output.accesskit_update.unwrap();
    for (name, expanded) in [("File", false), ("Edit", true)] {
        assert!(update.nodes.iter().any(|(_, node)| node.label() == Some(name)
            && node.is_expanded() == Some(expanded)));
    }
    workspace.set_windows_open_heading(None);
    workspace.answer_context_menu(None, &context);

    let key = |key| {
        vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]
    };
    render(&mut workspace, 980.0, key(egui::Key::F10));
    assert!(workspace.take_context_menu().is_none());
    render(&mut workspace, 980.0, key(egui::Key::ArrowRight));
    render(&mut workspace, 980.0, key(egui::Key::ArrowDown));
    let edit = workspace
        .take_context_menu()
        .expect("Edit menu from F10 and arrows");
    assert!(edit.anchor.x > request.anchor.x);
    workspace.answer_context_menu(None, &context);
    // The modal menu took the key-up for Down. A new Down after Alt
    // must work without the renderer having seen that release.
    workspace.toggle_windows_menu_focus();
    render(&mut workspace, 980.0, vec![]);
    assert_eq!(
        context.memory(|memory| memory.focused()),
        Some(workspace.menu_headings[0])
    );
    render(&mut workspace, 980.0, key(egui::Key::ArrowDown));
    let file = workspace
        .take_context_menu()
        .expect("Alt alone focuses File");
    assert_eq!(file.anchor, request.anchor);
}

#[test]
fn tab_passes_over_the_drawn_menu_bar_and_a_focus_request_reaches_it() {
    use egui::accesskit::{Action, ActionRequest, TreeId};
    use egui::{Event, Key, Modifiers};

    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let mut workspace = ArchiveWorkspace::new(None);
    workspace.set_native_context_menus(true);
    for caption in [true, false] {
        let mut render = |events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(980.0, 420.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                if caption {
                    workspace.show_windows_title_bar(ui, 32.0, 144.0);
                } else {
                    workspace.show_desktop_menu_bar(ui);
                }
                let _ = ui.button("After the menu bar");
            });
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap()
        };
        let tab = |modifiers| {
            vec![Event::Key {
                key: Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]
        };
        let focused = |update: &egui::accesskit::TreeUpdate| {
            update
                .nodes
                .iter()
                .find(|(id, _)| *id == update.focus)
                .and_then(|(_, node)| node.label().map(str::to_owned))
        };
        render(Vec::new());
        for modifiers in [Modifiers::NONE, Modifiers::NONE, Modifiers::SHIFT] {
            render(tab(modifiers));
            let update = render(Vec::new());
            assert_eq!(
                focused(&update).as_deref(),
                Some("After the menu bar"),
                "caption: {caption}"
            );
        }
        let update = render(Vec::new());
        let (edit, node) = update
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("Edit"))
            .expect("the Edit heading");
        assert!(node.supports_action(Action::Focus));
        assert!(node.supports_action(Action::Click));
        render(vec![Event::AccessKitActionRequest(ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: *edit,
            data: None,
        })]);
        let update = render(Vec::new());
        assert_eq!(focused(&update).as_deref(), Some("Edit"));
        // Tab leaves the heading for the control after the bar.
        render(tab(Modifiers::NONE));
        assert_eq!(
            focused(&render(Vec::new())).as_deref(),
            Some("After the menu bar")
        );
        context.memory_mut(|memory| memory.stop_text_input());
    }
}

/// A menu gives the keyboard back as soon as an item is chosen. The key that
/// chose the item must not also reach the control that had the keyboard (#724).
#[test]
fn the_key_that_chooses_a_menu_item_does_nothing_else() {
    use egui::{Event, Key, Modifiers};

    for (key, text_field) in [
        (Key::Enter, false),
        (Key::Space, false),
        (Key::Enter, true),
        (Key::Space, true),
    ] {
        let context = egui::Context::default();
        context.set_os(egui::os::OperatingSystem::Nix);
        configure_style(&context);
        context.enable_accesskit();
        let mut workspace = ArchiveWorkspace::new(None);
        let mut presses = 0;
        let mut text = "draft".to_owned();
        let mut controls = [egui::Id::NULL; 2];
        let mut render = |events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(980.0, 670.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                workspace.show_desktop_menu_bar(ui);
                let button = ui.button("After the menu bar");
                presses += usize::from(button.clicked());
                let field = ui.text_edit_singleline(&mut text);
                controls = [button.id, field.id];
            });
            output.textures_delta.clear();
            let update = output.platform_output.accesskit_update.unwrap();
            let focused = update.nodes.iter().find(|(id, _)| *id == update.focus);
            let name = focused.and_then(|(_, node)| node.label().map(str::to_owned));
            (name.unwrap_or_default(), controls)
        };
        let (_, controls) = render(vec![]);
        let control = controls[usize::from(text_field)];
        context.memory_mut(|memory| memory.request_focus(control));
        render(vec![]);
        render(archive_key(Key::V, Modifiers::ALT));
        let toolbar = crate::new_archive::platform_case("Hide Toolbar");
        for step in 0.. {
            assert!(step < 60, "the arrow keys reach {toolbar}");
            render(vec![]);
            if render(vec![]).0 == toolbar {
                break;
            }
            render(archive_key(Key::ArrowDown, Modifiers::NONE));
        }
        let mut events = archive_key(key, Modifiers::NONE);
        if key == Key::Space {
            events.insert(1, Event::Text(" ".into()));
        }
        render(events);
        render(vec![]);
        assert!(!egui::Popup::is_any_open(&context));
        assert_eq!(context.memory(|memory| memory.focused()), Some(control));
        assert_eq!(presses, 0, "{key:?}");
        assert_eq!(text, "draft", "{key:?}");
        assert!(!workspace.show_desktop_toolbar);
        context.memory_mut(|memory| memory.stop_text_input());
    }
}

/// Down opens the menu of a focused heading, as in a native menu bar, and the
/// keyboard does not also move to the control below the bar.
#[test]
fn down_on_a_menu_heading_opens_its_menu() {
    use egui::{Key, Modifiers};

    for caption in [true, false] {
        let context = egui::Context::default();
        configure_style(&context);
        let mut workspace = ArchiveWorkspace::new(None);
        workspace.set_native_context_menus(caption);
        let render = |workspace: &mut ArchiveWorkspace, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(980.0, 670.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                if caption {
                    workspace.show_windows_title_bar(ui, 32.0, 144.0);
                } else {
                    workspace.show_desktop_menu_bar(ui);
                }
                let _ = ui.button("After the menu bar");
            });
            output.textures_delta.clear();
        };
        render(&mut workspace, vec![]);
        let view = workspace.menu_headings[2];
        context.memory_mut(|memory| memory.request_focus(view));
        render(&mut workspace, vec![]);
        render(&mut workspace, archive_key(Key::ArrowDown, Modifiers::NONE));
        render(&mut workspace, vec![]);
        render(&mut workspace, vec![]);
        assert_eq!(
            context.memory(|memory| memory.focused()),
            Some(view),
            "caption: {caption}"
        );
        if caption {
            assert!(workspace.take_context_menu().is_some());
        } else {
            assert!(egui::Popup::is_any_open(&context));
        }
    }
}

#[test]
fn windows_caption_menu_shows_current_commands_after_the_export_picker_closes() {
    use egui::{Event, Key, Modifiers};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::Poll;

    let press = |key, modifiers| Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    for (width, reply_in_same_frame, dismissal) in [
        (980.0, true, None),
        (280.0, false, None),
        (980.0, false, Some(press(Key::Escape, Modifiers::NONE))),
        (980.0, false, Some(Event::WindowFocused(false))),
    ] {
        let context = egui::Context::default();
        configure_style(&context);
        let fixture = Fixture::new(b"notes.txt");
        let mut workspace = moving_workspace(&fixture, &context);
        workspace.set_native_context_menus(true);

        let picker_ready = Arc::new(AtomicBool::new(reply_in_same_frame));
        let ready = picker_ready.clone();
        workspace.native_picker = Some(PendingNativePicker {
            generation: workspace.generation,
            purpose: NativePickerPurpose::ExportListing,
            future: Box::pin(std::future::poll_fn(move |_| {
                if ready.load(Ordering::Relaxed) {
                    Poll::Ready(Ok(None))
                } else {
                    Poll::Pending
                }
            })),
            waker: Waker::noop().clone(),
        });
        assert!(!workspace.toolbar_state().can_export_listing);

        let render = |workspace: &mut ArchiveWorkspace, events: Vec<Event>| {
            let input = egui::RawInput {
                focused: !events
                    .iter()
                    .any(|event| matches!(event, Event::WindowFocused(false))),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 420.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                workspace.show_windows_title_bar(ui, 32.0, 144.0);
            });
            output.textures_delta.clear();
        };
        render(&mut workspace, vec![]);
        render(&mut workspace, vec![press(Key::A, Modifiers::ALT)]);
        workspace.poll_native_picker(&context);

        if !reply_in_same_frame {
            assert!(workspace.take_context_menu().is_none());
            if let Some(event) = &dismissal {
                render(&mut workspace, vec![event.clone()]);
            }
            picker_ready.store(true, Ordering::Relaxed);
            workspace.poll_native_picker(&context);
        }

        assert_eq!(workspace.status, "Listing export canceled.");
        if dismissal.is_some() {
            assert!(workspace.take_context_menu().is_none());
            continue;
        }
        let menu = workspace.take_context_menu().expect("Alt+A opens Archive");
        let commands = if let Some((index, _)) = workspace.windows_menu_heading() {
            let MenuEntry::Submenu { title, entries, .. } = &menu.entries[index] else {
                panic!()
            };
            assert_eq!(title, "Archive");
            entries
        } else {
            &menu.entries
        };
        assert!(commands.iter().any(|entry| matches!(
            entry,
            MenuEntry::Submenu { title, enabled: true, .. } if *title == crate::new_archive::platform_case("Export Listing")
        )));
        assert!(workspace.take_context_menu().is_none());
    }
}

#[test]
fn windows_caption_mnemonic_opens_go_without_typing_in_the_focused_editor() {
    use egui::{Event, Key, Modifiers};

    let key = |pressed, modifiers| Event::Key {
        key: Key::G,
        physical_key: Some(Key::G),
        pressed,
        repeat: false,
        modifiers,
    };
    for width in [980.0, 280.0] {
        let context = egui::Context::default();
        configure_style(&context);
        let mut workspace = ArchiveWorkspace::new(None);
        workspace.set_native_context_menus(true);
        let field = egui::Id::unique("windows_caption_search");
        let render = |workspace: &mut ArchiveWorkspace, query: &mut String, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 420.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                workspace.show_windows_title_bar(ui, 32.0, 144.0);
                ui.add(egui::TextEdit::singleline(query).id(field));
            });
            output.textures_delta.clear();
        };
        let mut query = String::new();
        render(&mut workspace, &mut query, vec![]);
        context.memory_mut(|memory| memory.request_focus(field));
        render(
            &mut workspace,
            &mut query,
            vec![Event::Text("marker".into())],
        );
        assert_eq!(query, "marker");

        render(
            &mut workspace,
            &mut query,
            vec![
                Event::ModifiersChanged(Modifiers::ALT),
                key(true, Modifiers::ALT),
                Event::Text("g".into()),
                key(false, Modifiers::ALT),
                Event::ModifiersChanged(Modifiers::NONE),
            ],
        );
        let menu = workspace.take_context_menu().expect("Alt+G opens Go");
        let commands = if let Some((index, _)) = workspace.windows_menu_heading() {
            let MenuEntry::Submenu { title, entries, .. } = &menu.entries[index] else {
                panic!()
            };
            assert_eq!(title, "Go");
            entries
        } else {
            &menu.entries
        };
        assert!(matches!(commands.first(), Some(MenuEntry::Item { title, .. }) if title == "Back"));
        assert_eq!(query, "marker", "caption width {width}");
        workspace.answer_context_menu(None, &context);

        render(
            &mut workspace,
            &mut query,
            vec![
                Event::ModifiersChanged(Modifiers::ALT),
                key(true, Modifiers::ALT),
                Event::Text("g".into()),
                key(false, Modifiers::ALT),
                Event::ModifiersChanged(Modifiers::NONE),
                key(true, Modifiers::NONE),
                Event::Text("g".into()),
                key(false, Modifiers::NONE),
            ],
        );
        assert!(workspace.take_context_menu().is_some());
        assert_eq!(
            query, "markerg",
            "ordinary same-frame typing survives at width {width}"
        );
    }
}

#[test]
fn portable_inspector_tabs_fit_at_compact_zoom() {
    let context = egui::Context::default();
    configure_style(&context);
    let fixture = Fixture::new(b"entry.txt");
    let document = fixture.document();
    let mut workspace = ArchiveWorkspace::new(None);
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(106.0, 360.0));
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(bounds),
            ..Default::default()
        },
        |ui| workspace.tabbed_inspector(ui, &document),
    );
    output.textures_delta.clear();
    for label in ["File", "Info", "Hex"] {
        let (text, clip) = painted_text_rect(&output, label).expect(label);
        assert!(
            bounds.intersect(clip).contains_rect(text),
            "{label} is clipped: {text:?}"
        );
    }
}

#[test]
fn compact_inspector_heading_leaves_room_for_the_preview_action() {
    let context = egui::Context::default();
    configure_style(&context);
    let fixture = Fixture::new(b"A long filename that must fit next to the preview button.txt");
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().expect("opened ZIP");
    let entry = document.entry(0).expect("first entry");
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(106.0, 360.0));
    let render = |workspace: &mut ArchiveWorkspace, events| {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                events,
                ..Default::default()
            },
            |ui| workspace.inspector_file_heading(ui, entry, true),
        );
        output.textures_delta.clear();
    };
    render(&mut workspace, vec![]);
    let pos = egui::pos2(bounds.right() - 14.5, 13.5);
    for pressed in [true, false] {
        render(
            &mut workspace,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert!(workspace.preview_window_title().is_some());
}

#[test]
fn the_view_menu_sorts_and_picks_columns_from_the_keyboard() {
    // The checked item of a View submenu, matched by its command.
    fn checked(menus: &[MenuEntry], submenu: &str) -> Vec<WorkspaceCommand> {
        let view = menus
            .iter()
            .find_map(|entry| match entry {
                MenuEntry::Submenu { title, entries, .. } if title == "View" => Some(entries),
                _ => None,
            })
            .expect("View menu");
        let entries = view
            .iter()
            .find_map(|entry| match entry {
                MenuEntry::Submenu { title, entries, .. }
                    if title.eq_ignore_ascii_case(submenu) =>
                {
                    Some(entries)
                }
                _ => None,
            })
            .expect("View submenu");
        entries
            .iter()
            .filter_map(|entry| match entry {
                MenuEntry::Item {
                    checked: Some(true),
                    command: MenuCommand::Workspace(command),
                    ..
                } => Some(command.clone()),
                _ => None,
            })
            .collect()
    }

    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"b.txt", b"short"), (b"a.txt", b"much longer")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::List, &context);
    finish_job(&mut workspace);
    let names = |workspace: &ArchiveWorkspace| {
        let document = workspace.document.as_ref().unwrap();
        workspace
            .rows
            .iter()
            .map(|row| {
                document.snapshot.entries[row.entry.unwrap()]
                    .name
                    .display
                    .clone()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        checked(
            &workspace.desktop_menus(),
            &crate::new_archive::platform_case("Sort By")
        ),
        [WorkspaceCommand::SortBy(None)]
    );

    workspace.dispatch_command(WorkspaceCommand::SortBy(Some(Column::Size)), &context);
    finish_job(&mut workspace);
    assert_eq!(names(&workspace), ["b.txt", "a.txt"]);
    assert_eq!(
        checked(
            &workspace.desktop_menus(),
            &crate::new_archive::platform_case("Sort By")
        ),
        [
            WorkspaceCommand::SortBy(Some(Column::Size)),
            WorkspaceCommand::SortDescending(false)
        ]
    );
    workspace.dispatch_command(WorkspaceCommand::SortDescending(true), &context);
    finish_job(&mut workspace);
    assert_eq!(names(&workspace), ["a.txt", "b.txt"]);
    workspace.dispatch_command(WorkspaceCommand::SortBy(Some(Column::Name)), &context);
    finish_job(&mut workspace);
    assert_eq!(names(&workspace), ["a.txt", "b.txt"]);
    assert_eq!(
        workspace.list_order.sort.map(|sort| sort.descending),
        Some(false),
        "another column starts ascending"
    );
    workspace.dispatch_command(WorkspaceCommand::SortBy(None), &context);
    finish_job(&mut workspace);
    assert_eq!(names(&workspace), ["b.txt", "a.txt"]);

    workspace.column_mask &= !Column::Packed.bit();
    let columns = workspace.column_mask;
    assert!(
        !checked(&workspace.desktop_menus(), "Visible columns")
            .contains(&WorkspaceCommand::ToggleColumn(Column::Packed))
    );
    workspace.dispatch_command(WorkspaceCommand::ToggleColumn(Column::Packed), &context);
    assert_eq!(workspace.column_mask, columns ^ Column::Packed.bit());
    assert!(
        checked(&workspace.desktop_menus(), "Visible columns")
            .contains(&WorkspaceCommand::ToggleColumn(Column::Packed))
    );
    workspace.dispatch_command(WorkspaceCommand::ToggleColumn(Column::Name), &context);
    assert_eq!(
        workspace.column_mask,
        columns ^ Column::Packed.bit(),
        "Name stays"
    );
}

#[test]
fn the_view_menu_opens_each_inspector_page() {
    // The enabled state, check state and command of each page item.
    fn pages(workspace: &ArchiveWorkspace) -> Vec<(String, bool, Option<bool>, WorkspaceCommand)> {
        fn submenu<'a>(entries: &'a [MenuEntry], name: &str) -> &'a [MenuEntry] {
            entries
                .iter()
                .find_map(|entry| match entry {
                    MenuEntry::Submenu { title, entries, .. }
                        if title.eq_ignore_ascii_case(name) =>
                    {
                        Some(entries)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{name} submenu"))
        }
        let menus = workspace.desktop_menus();
        submenu(submenu(&menus, "View"), "Inspector tab")
            .iter()
            .filter_map(|entry| match entry {
                MenuEntry::Item {
                    title,
                    enabled,
                    checked,
                    command: MenuCommand::Workspace(command),
                    ..
                } => Some((title.clone(), *enabled, *checked, command.clone())),
                _ => None,
            })
            .collect()
    }

    let fixture = Fixture::new(b"page.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    assert_eq!(
        pages(&workspace),
        [
            (
                if cfg!(windows) { "Preview" } else { "File" }.into(),
                true,
                Some(true),
                WorkspaceCommand::SelectInspectorTab(0)
            ),
            (
                "Info".into(),
                true,
                Some(false),
                WorkspaceCommand::SelectInspectorTab(1)
            ),
            (
                "Hex".into(),
                true,
                Some(false),
                WorkspaceCommand::SelectInspectorTab(2)
            ),
        ]
    );

    workspace.dispatch_command(WorkspaceCommand::ToggleInspector, &context);
    assert!(!workspace.show_inspector);
    let (_, _, _, hex) = pages(&workspace).remove(2);
    workspace.dispatch_command(hex, &context);
    assert!(
        workspace.show_inspector,
        "a hidden Inspector opens on the page"
    );
    assert_eq!(workspace.inspector_tab, 2);
    assert_eq!(
        pages(&workspace)
            .into_iter()
            .map(|(_, _, checked, _)| checked)
            .collect::<Vec<_>>(),
        [Some(false), Some(false), Some(true)]
    );

    workspace.close(&context);
    assert!(workspace.document.is_none());
    assert!(
        pages(&workspace).iter().all(|(_, enabled, _, _)| !enabled),
        "the pages need an archive"
    );
}

#[test]
fn desktop_menus_keep_archive_update_modes_and_list_size_reachable() {
    fn submenu<'a>(entries: &'a [MenuEntry], name: &str) -> &'a [MenuEntry] {
        entries
            .iter()
            .find_map(|entry| match entry {
                MenuEntry::Submenu {
                    title,
                    entries,
                    enabled: true,
                } if title == name => Some(entries.as_slice()),
                _ => None,
            })
            .expect("enabled submenu")
    }

    fn includes(entries: &[MenuEntry], command: &WorkspaceCommand) -> bool {
        entries.iter().any(|entry| {
            matches!(entry, MenuEntry::Item {
            command: MenuCommand::Workspace(actual), enabled: true, ..
        } if actual == command)
        })
    }

    let fixture = Fixture::new(b"folder/Guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let menus = workspace.desktop_menus();
    let update = submenu(
        submenu(&menus, "Archive"),
        &crate::new_archive::platform_case("Update from Disk"),
    );
    for mode in [UpdateMode::UpdateNewer, UpdateMode::Freshen] {
        assert!(includes(update, &WorkspaceCommand::AddFiles(mode)));
        assert!(includes(update, &WorkspaceCommand::AddFolder(mode)));
    }
    assert!(includes(
        update,
        &WorkspaceCommand::AddFolder(UpdateMode::Synchronize)
    ));
    assert!(includes(
        submenu(&menus, "View"),
        &WorkspaceCommand::ToggleLargeListIcons
    ));

    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let ordinary_rows = workspace.marquee_lanes[0].footprint().height();
    workspace.dispatch_command(WorkspaceCommand::ToggleLargeListIcons, &context);
    native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    assert!(workspace.marquee_lanes[0].footprint().height() > ordinary_rows);
}

#[test]
fn desktop_toolbar_shows_full_disabled_labels_and_toggles_files_without_an_archive() {
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = ArchiveWorkspace::new(None);
    assert!(!workspace.toolbar_state().can_add);
    assert!(!workspace.toolbar_state().can_extract_all);
    let render = |workspace: &mut ArchiveWorkspace, events| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(920.0, 620.0),
            )),
            events,
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| workspace.desktop_toolbar(ui));
        output.textures_delta.clear();
        output
    };
    let output = render(&mut workspace, vec![]);
    for label in ["Add files", "Extract"] {
        let (text, clip) = painted_text_rect(&output, label).expect("full startup label");
        assert!(
            clip.contains_rect(text),
            "label {label} at {text:?} is clipped to {clip:?}"
        );
    }
    let position = painted_text_rect(&output, "Files").unwrap().0.center();
    render(&mut workspace, vec![egui::Event::PointerMoved(position)]);
    assert!(workspace.toolbar_state().favorites_visible);
    for pressed in [true, false] {
        render(
            &mut workspace,
            vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
    assert!(!workspace.toolbar_state().favorites_visible);
    assert!(workspace.document.is_none());

    let menus = workspace.desktop_menus();
    let mut position = 0;
    for menu in &menus {
        if let MenuEntry::Submenu { title, entries, .. } = menu
            && title == "View"
        {
            position += 1;
            for entry in entries {
                if matches!(
                    entry,
                    MenuEntry::Item {
                        command: MenuCommand::Workspace(WorkspaceCommand::ToggleFavorites),
                        ..
                    }
                ) {
                    workspace.activate_desktop_menu(&menus, position, &context);
                    assert!(workspace.toolbar_state().favorites_visible);
                    return;
                }
                position += entry.lines();
            }
            break;
        }
        position += menu.lines();
    }
    panic!("View should include the Files pane command");
}

#[test]
fn desktop_view_menu_hides_and_restores_the_toolbar_across_restarts() {
    let fixture = Fixture::new(b"Guide.txt");
    let settings = fixture.path.with_file_name("toolbar-visibility.json");
    let context = egui::Context::default();
    configure_style(&context);

    let render = |workspace: &mut ArchiveWorkspace| {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(920.0, 620.0),
                )),
                ..Default::default()
            },
            |ui| workspace.desktop_toolbar(ui),
        );
        output.textures_delta.clear();
        output
    };
    let choose_view = |workspace: &mut ArchiveWorkspace, label: &str| {
        let menus = workspace.desktop_menus();
        let mut position = 0;
        for menu in &menus {
            if let MenuEntry::Submenu { title, entries, .. } = menu
                && title == "View"
            {
                position += 1;
                for entry in entries {
                    if matches!(entry, MenuEntry::Item {
                        title, enabled: true, ..
                    } if title == label)
                    {
                        workspace.activate_desktop_menu(&menus, position, &context);
                        return;
                    }
                    position += entry.lines();
                }
                break;
            }
            position += menu.lines();
        }
        panic!("View should offer {label} at startup");
    };

    let mut workspace = ArchiveWorkspace::new(None);
    workspace.load_settings(settings.clone(), &context);
    assert!(painted_text_rect(&render(&mut workspace), "Open").is_some());
    choose_view(
        &mut workspace,
        &crate::new_archive::platform_case("Hide Toolbar"),
    );
    assert!(painted_text_rect(&render(&mut workspace), "Open").is_none());
    drop(workspace);

    let mut workspace = opened_workspace(&fixture, &context);
    workspace.load_settings(settings, &context);
    assert!(painted_text_rect(&render(&mut workspace), "Open").is_none());
    workspace.dispatch_command(WorkspaceCommand::FocusSearch, &context);
    let searching = render(&mut workspace);
    assert!(painted_text_rect(&searching, "Close search").is_some());
    assert!(painted_text_rect(&searching, "Open").is_none());
    choose_view(
        &mut workspace,
        &crate::new_archive::platform_case("Show Toolbar"),
    );
    let restored = render(&mut workspace);
    assert!(painted_text_rect(&restored, "Open").is_some());
    assert!(painted_text_rect(&restored, "Close search").is_some());
}

#[test]
fn clicking_show_toolbar_after_alt_v_preserves_archive_search_focus() {
    use egui::{Event, Key, Modifiers, PointerButton};

    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Nix);
    configure_style(&context);
    // The popup starts with a small area estimate even in a tall workspace.
    // Its rows should fit the window, without inheriting that estimate.
    context.global_style_mut(|style| style.spacing.default_area_size.y = 96.0);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_desktop_toolbar = false;
    workspace.dispatch_command(WorkspaceCommand::FocusSearch, &context);

    let render = |workspace: &mut ArchiveWorkspace, events| {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 780.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                workspace.show_desktop_menu_bar(ui);
                workspace.desktop_toolbar(ui);
                desktop_menu::finish_menu_keyboard_focus(ui.ctx());
            },
        );
        output.textures_delta.clear();
        output
    };
    render(&mut workspace, vec![Event::Text("guide".into())]);
    assert_eq!(workspace.query, "guide");

    render(
        &mut workspace,
        vec![
            Event::ModifiersChanged(Modifiers::ALT),
            Event::Key {
                key: Key::V,
                physical_key: Some(Key::V),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::ALT,
            },
            Event::ModifiersChanged(Modifiers::NONE),
        ],
    );
    render(&mut workspace, vec![]);
    let menu = render(&mut workspace, vec![]);
    let (label, _) = painted_text_rect(&menu, &crate::new_archive::platform_case("Show Toolbar"))
        .expect("visible View action");
    let position = label.center();
    render(&mut workspace, vec![Event::PointerMoved(position)]);
    for pressed in [true, false] {
        render(
            &mut workspace,
            vec![Event::PointerButton {
                pos: position,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }

    assert!(workspace.show_desktop_toolbar);
    assert!(!egui::Popup::is_any_open(&context));
    render(&mut workspace, vec![Event::Text("x".into())]);
    assert_eq!(workspace.query, "guidex");
}

#[test]
fn edit_menu_undo_and_redo_act_on_search_before_archive_history() {
    use egui::{Event, Key, Modifiers, PointerButton};

    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Nix);
    configure_style(&context);
    context.global_style_mut(|style| style.spacing.default_area_size.y = 96.0);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.edit(EditAction::Comment("staged".into()), &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::FocusSearch, &context);
    let size = egui::vec2(1280.0, 780.0);
    let mut frame = 0;
    let mut render = |workspace: &mut ArchiveWorkspace, events| {
        frame += 1;
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                time: Some(f64::from(frame) * 0.1),
                events,
                ..Default::default()
            },
            |ui| {
                workspace.apply_pending_text_history(ui.ctx());
                workspace.show_desktop_menu_bar(ui);
                workspace.desktop_toolbar(ui);
                desktop_menu::finish_menu_keyboard_focus(ui.ctx());
            },
        );
        output.textures_delta.clear();
        output
    };
    render(&mut workspace, vec![]);
    render(&mut workspace, vec![Event::Text("guide".into())]);
    finish_job(&mut workspace);
    assert_eq!(workspace.query, "guide");

    for (label, query) in [("Undo", ""), ("Redo", "guide")] {
        let mut open = vec![Event::ModifiersChanged(Modifiers::ALT)];
        open.extend(archive_key(Key::E, Modifiers::ALT));
        open.push(Event::ModifiersChanged(Modifiers::NONE));
        render(&mut workspace, open);
        render(&mut workspace, vec![]);
        let menu = render(&mut workspace, vec![]);
        // The Windows toolbar also has an Undo button. The popup is
        // painted in the foreground, after the toolbar.
        let (button, _) = painted_text_rects(&menu, label)
            .pop()
            .expect("the painted Edit command");
        let position = button.center();
        render(&mut workspace, vec![Event::PointerMoved(position)]);
        for pressed in [true, false] {
            render(
                &mut workspace,
                vec![Event::PointerButton {
                    pos: position,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        render(&mut workspace, vec![]);
        finish_job(&mut workspace);
        assert!(context.text_edit_focused(), "{label} returns to Search");
        assert_eq!(workspace.query, query, "{label} changes the search query");
        assert!(
            workspace.has_staged_edits(),
            "{label} preserves archive history"
        );
    }

    workspace.set_native_context_menus(true);
    // Start on File, then pick Undo and Redo from Edit. The intervening
    // nested submenus all count toward the Win32 command ID.
    workspace.caption.headings = vec![egui::Rect::ZERO; workspace.desktop_menus().len()];
    for (offset, query) in [(0, ""), (1, "guide")] {
        workspace.open_desktop_menu(
            desktop_menu::DesktopMenuTarget::Heading(0),
            egui::Pos2::ZERO,
            &context,
        );
        let menu = workspace.take_context_menu().expect("native title menus");
        assert_eq!(workspace.windows_menu_heading().unwrap().0, 0);
        workspace.set_windows_open_heading(Some(1));
        let index = menu.entries[0].lines() + 1 + offset;
        assert!(matches!(
            menu.entry(index),
            Some(MenuEntry::Item { enabled: true, .. })
        ));
        workspace.answer_context_menu(Some(index), &context);
        render(&mut workspace, vec![]);
        render(&mut workspace, vec![]);
        finish_job(&mut workspace);
        assert_eq!(workspace.query, query, "the native menu uses text history");
        assert!(workspace.has_staged_edits());
    }
}

#[test]
fn closing_archive_search_clears_the_filter_with_its_toolbar_button_hidden() {
    let fixture = Fixture::new(b"Guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    assert_eq!(workspace.rows.len(), 1);
    workspace
        .desktop_toolbar_layout
        .set_visible(ToolbarItem::Search, false);
    workspace.show_search = true;
    workspace.dispatch_command(
        WorkspaceCommand::SearchQuery("missing-name".into()),
        &context,
    );
    finish_job(&mut workspace);
    assert!(workspace.rows.is_empty());
    let render = |workspace: &mut ArchiveWorkspace, events| {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(920.0, 620.0),
                )),
                events,
                ..Default::default()
            },
            |ui| workspace.desktop_toolbar(ui),
        );
        output.textures_delta.clear();
        output
    };
    let frame = render(&mut workspace, vec![]);
    let pos = painted_text_rect(&frame, "Close search")
        .unwrap()
        .0
        .center();
    render(&mut workspace, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        render(
            &mut workspace,
            vec![egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
    assert!(!workspace.toolbar_state().search_visible);
    finish_job(&mut workspace);
    assert!(workspace.applied_query.is_empty());
    assert_eq!(workspace.rows.len(), 1);
}

#[test]
fn files_footer_tooltip_keeps_clear_of_native_search_controls() {
    const TOOLTIP: &str = "Unpin Folder";

    fn count_labels(shape: &egui::Shape) -> usize {
        match shape {
            egui::Shape::Text(text) => usize::from(text.galley.job.text == TOOLTIP),
            egui::Shape::Vec(shapes) => shapes.iter().map(count_labels).sum(),
            _ => 0,
        }
    }

    let context = egui::Context::default();
    context.all_styles_mut(|style| {
        style.interaction.tooltip_delay = 0.0;
        style.interaction.show_tooltips_only_when_still = false;
    });
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0));
    let search = egui::Rect::from_min_size(egui::pos2(8.0, 130.0), egui::vec2(200.0, 26.0));
    let mut button = egui::Pos2::ZERO;
    for frame in 0..6 {
        let events = if frame == 0 {
            Vec::new()
        } else {
            vec![egui::Event::PointerMoved(button)]
        };
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(f64::from(frame) * 0.2),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.add_space(150.0);
                    let response = files_footer_button(
                        ui,
                        LineIcon::NewFolder,
                        TOOLTIP,
                        true,
                        None,
                        Some(search),
                    );
                    button = response.rect.center();
                });
            },
        );
        output.textures_delta.clear();
        if let Some((label, clip)) = painted_text_rect(&output, TOOLTIP) {
            assert_eq!(
                output
                    .shapes
                    .iter()
                    .map(|shape| count_labels(&shape.shape))
                    .sum::<usize>(),
                1
            );
            assert!(
                label.bottom() < search.top(),
                "{label:?} overlaps {search:?}"
            );
            assert!(clip.contains_rect(label));
            return;
        }
    }
    panic!("the Files tooltip did not appear on hover");
}

#[cfg(target_os = "macos")]
#[test]
fn macos_inspector_loads_a_large_preview_only_after_the_user_asks() {
    let fixture = Fixture::new(b"large.bin");
    let payload_size = jobs::DESKTOP_PREVIEW_BYTES as usize + 1;
    let mut payload = vec![0xff; payload_size];
    payload[payload_size - 13..].copy_from_slice(b"verified tail");
    fs::write(&fixture.path, stored_zip(b"large.bin", &payload)).unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    assert!(
        workspace.current.is_none(),
        "large selection began an automatic read"
    );
    let size = egui::vec2(1280.0, 800.0);
    for (frame, tab) in [0, 1, 2].into_iter().enumerate() {
        workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(tab), &context);
        let output = native_workspace_frame(&context, &mut workspace, size, frame as u32, vec![]);
        let (button, clip) =
            painted_text_rect(&output, "Load Full Preview").expect("large preview action");
        assert!(clip.intersects(button));
        assert!(painted_text_rect(&output, "File size: 25.0 MiB (26,214,401 bytes)").is_some());
        assert!(workspace.current.is_none());
    }
    let output = native_workspace_frame(&context, &mut workspace, size, 4, vec![]);
    let (button, _) = painted_text_rect(&output, "Load Full Preview").unwrap();
    click_workspace(
        &context,
        &mut workspace,
        size,
        button.center(),
        egui::PointerButton::Primary,
        5,
    );
    finish_job(&mut workspace);
    let preview = &workspace
        .preview
        .as_ref()
        .expect("explicit preview completed")
        .preview;
    assert!(preview.crc32_verified);
    assert_eq!(preview.bytes.len(), payload_size);
    assert!(preview.bytes.ends_with(b"verified tail"));
}

/// The button that loads the preview goes away when it is pressed. The focus
/// must not go with it.
#[test]
fn loading_a_large_preview_from_the_keyboard_keeps_the_focus_in_the_inspector() {
    let fixture = Fixture::new(b"large.bin");
    let payload = vec![b'a'; jobs::DESKTOP_PREVIEW_BYTES as usize + 1];
    fs::write(&fixture.path, stored_zip(b"large.bin", &payload)).unwrap();
    let context = egui::Context::default();
    context.enable_accesskit();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(cfg!(target_os = "macos"));
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(0), &context);
    let size = egui::vec2(1280.0, 800.0);
    let mut number = 0;
    let mut frame = |workspace: &mut ArchiveWorkspace, events| {
        number += 1;
        native_workspace_frame(&context, workspace, size, number, events)
    };
    frame(&mut workspace, vec![]);
    let output = frame(&mut workspace, vec![]);
    let update = output.platform_output.accesskit_update.unwrap();
    let button = update
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some("Load Full Preview"))
        .expect("the button")
        .0;
    frame(
        &mut workspace,
        vec![egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Focus,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: button,
                data: None,
            },
        )],
    );
    let focused = || context.memory(|memory| memory.focused());
    assert_eq!(focused().map(|id| id.accesskit_id()), Some(button));
    let space = |pressed| egui::Event::Key {
        key: egui::Key::Space,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&mut workspace, vec![space(true), space(false)]);
    for _ in 0..3 {
        frame(&mut workspace, vec![]);
    }
    assert_eq!(focused(), Some(pane_focus::Pane::Inspector.id()));
    finish_job(&mut workspace);
    for _ in 0..3 {
        frame(&mut workspace, vec![]);
    }
    assert!(workspace.preview.is_some());
    assert_eq!(focused(), Some(pane_focus::Pane::Inspector.id()));
}

#[test]
fn clicking_empty_archive_space_clears_the_selected_file() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(cfg!(target_os = "macos"));
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(2), &context);
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let list = workspace.list_rect.expect("archive row viewport");
    let output = click_workspace(
        &context,
        &mut workspace,
        size,
        list.left_bottom() + egui::vec2(40.0, -40.0),
        egui::PointerButton::Primary,
        2,
    );
    assert_eq!(workspace.selection_count(), 0);
    assert!(workspace.selected.is_none() && workspace.preview.is_none());
    assert!(workspace.selection_anchor.is_none());
    assert!(workspace.context_menu.is_none() && workspace.drawn_menu.is_none());
    if cfg!(target_os = "macos") {
        assert!(painted_text_rect(&output, "Archive info").is_some());
    }
}

#[test]
fn icon_names_select_files_and_open_folders() {
    let fixture = Fixture::new(b"Documents/Guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::ViewIcons, &context);
    finish_job(&mut workspace);
    let size = egui::vec2(900.0, 660.0);
    let root = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let (folder_name, _) = painted_text_rect(&root, "Documents").expect("folder tile name");
    click_workspace(
        &context,
        &mut workspace,
        size,
        folder_name.center(),
        egui::PointerButton::Primary,
        2,
    );
    assert_eq!(workspace.selection_count(), 1, "clicking the folder name");
    click_workspace(
        &context,
        &mut workspace,
        size,
        folder_name.center(),
        egui::PointerButton::Primary,
        4,
    );
    finish_job(&mut workspace);
    let inside = native_workspace_frame(&context, &mut workspace, size, 8, vec![]);
    assert_eq!(workspace.applied_folder.as_deref(), Some("Documents/"));
    let (file_name, _) = painted_text_rect(&inside, "Guide.txt").expect("file tile name");
    click_workspace(
        &context,
        &mut workspace,
        size,
        file_name.center(),
        egui::PointerButton::Primary,
        9,
    );
    assert_eq!(workspace.selected, Some(0));
}

#[test]
fn opening_a_replacement_archive_returns_each_view_to_its_first_entry() {
    let fixture = Fixture::new(b"unused.txt");
    let replacement = fixture.directory.join("replacement.zip");
    for (path, prefix) in [(&fixture.path, "original"), (&replacement, "replacement")] {
        let names: Vec<_> = (0..100)
            .map(|index| format!("{prefix}-{index:02}.txt"))
            .collect();
        let entries: Vec<_> = names
            .iter()
            .map(|name| (name.as_bytes(), b"x".as_slice()))
            .collect();
        fs::write(path, stored_zip_entries(&entries)).unwrap();
    }

    for mode in [
        ViewMode::Outline,
        ViewMode::List,
        ViewMode::FlatList,
        ViewMode::Columns,
        ViewMode::Icons,
    ] {
        let context = egui::Context::default();
        configure_style(&context);
        let mut workspace = ArchiveWorkspace {
            preferred_view: mode,
            ..Default::default()
        };
        workspace.open(fixture.path.clone(), &context);
        finish_job(&mut workspace);
        let size = egui::vec2(1280.0, 800.0);
        let initial = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
        let (first, clip) =
            painted_text_rect(&initial, "original-00.txt").expect("first entry at startup");
        assert!(clip.contains_rect(first), "{mode:?}");
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            1,
            vec![
                egui::Event::PointerMoved(first.center()),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -10_000.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Trackpad,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let scrolled = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
        assert!(
            painted_text_rect(&scrolled, "original-99.txt")
                .is_some_and(|(rect, clip)| clip.contains_rect(rect)),
            "{mode:?} must scroll to the end of the original archive"
        );

        // Leave the grid hidden while the second archive opens. Switching back
        // should clear the old grid position on its first frame, too.
        let hidden_grid = mode == ViewMode::Icons;
        let mut frame = 3;
        if hidden_grid {
            workspace.dispatch_command(WorkspaceCommand::ViewOutline, &context);
            finish_job(&mut workspace);
            native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
            frame += 1;

            workspace.dispatch_command(WorkspaceCommand::ViewIcons, &context);
            finish_job(&mut workspace);
            let grid = native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
            assert!(
                painted_text_rect(&grid, "original-99.txt")
                    .is_some_and(|(rect, clip)| clip.contains_rect(rect)),
                "the grid should keep its position within the same archive"
            );
            frame += 1;

            workspace.dispatch_command(WorkspaceCommand::ViewOutline, &context);
            finish_job(&mut workspace);
        }

        workspace.open(replacement.clone(), &context);
        finish_job(&mut workspace);
        if hidden_grid {
            native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
            workspace.dispatch_command(WorkspaceCommand::ViewIcons, &context);
            finish_job(&mut workspace);
            frame += 1;
        }
        let opened = native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
        let (first_replacement, clip) = painted_text_rect(&opened, "replacement-00.txt")
            .unwrap_or_else(|| {
                panic!("{mode:?} should show the first entry after opening another archive")
            });
        assert!(clip.contains_rect(first_replacement), "{mode:?}");
        assert_eq!(first_replacement.top(), first.top(), "{mode:?}");
    }
}

#[test]
fn archive_rows_stop_at_both_ends_of_trackpad_scrolling() {
    let fixture = Fixture::new(b"unused.txt");
    let names: Vec<_> = (0..100)
        .map(|index| format!("row-{index:02}.txt"))
        .collect();
    let entries: Vec<_> = names
        .iter()
        .map(|name| (name.as_bytes(), b"x".as_slice()))
        .collect();
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    let size = egui::vec2(1280.0, 800.0);
    let initial = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let (first, _) = painted_text_rect(&initial, &names[0]).expect("first row at the top");
    let viewport = workspace.list_rect.expect("archive row viewport");
    let wheel = |delta, source, phase| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, delta),
        phase,
        source,
        modifiers: egui::Modifiers::NONE,
    };
    use egui::{MouseWheelSource as Source, TouchPhase as Phase};
    let mut render =
        |index, events| native_workspace_frame(&context, &mut workspace, size, index, events);
    render(
        1,
        vec![
            egui::Event::PointerMoved(viewport.center()),
            wheel(0.0, Source::Trackpad, Phase::Start),
            wheel(-10_000.0, Source::Trackpad, Phase::Move),
        ],
    );
    let bottom = render(2, vec![]);
    let (last, clip) = painted_text_rect(&bottom, &names[99]).expect("last row at the bottom");
    assert!(
        clip.contains_rect(last)
            && (last.center().y - (viewport.bottom() - METRICS.list_row / 2.0)).abs() < 2.0,
        "last row must stop at the viewport edge: {last:?}, {viewport:?}"
    );
    render(
        3,
        vec![
            wheel(0.0, Source::Trackpad, Phase::End),
            wheel(-250.0, Source::Momentum, Phase::Move),
        ],
    );
    for index in 4..8 {
        let frame = render(index, vec![]);
        assert_eq!(
            painted_text_rect(&frame, &names[99]).map(|(rect, _)| rect),
            Some(last),
            "continued momentum at the bottom must not move the last row"
        );
    }

    render(
        8,
        vec![
            wheel(0.0, Source::Trackpad, Phase::Start),
            wheel(35.0, Source::Trackpad, Phase::Move),
        ],
    );
    let reverse = render(9, vec![]);
    assert!(
        painted_text_rect(&reverse, &names[98]).is_some_and(|(rect, _)| rect.top() > last.top()),
        "reversing the gesture must move the viewport immediately"
    );

    render(10, vec![wheel(10_000.0, Source::Trackpad, Phase::Move)]);
    let top = render(11, vec![]);
    assert_eq!(
        painted_text_rect(&top, &names[0]).map(|(rect, _)| rect),
        Some(first),
        "scrolling past the other end must also stop at the first row"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_sidebars_stop_at_both_ends_under_trackpad_momentum() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.favorites_rows = (0..100)
        .map(|index| FavoritesRow {
            root_id: egui::Id::NULL,
            path: PathBuf::from(format!("place-{index:02}")),
            label: format!("Place {index:02}"),
            depth: 0,
            kind: FavoritesRowKind::Directory {
                expanded: false,
                count: None,
            },
            status: None,
        })
        .collect();
    let size = egui::vec2(1280.0, 440.0);
    let initial = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let wheel = |delta, source, phase| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, delta),
        phase,
        source,
        modifiers: egui::Modifiers::NONE,
    };
    use egui::{MouseWheelSource as Source, TouchPhase as Phase};
    for (index, (label, last_label)) in [
        ("Place 00", "Place 99"),
        ("Path", "Filename and archive metadata"),
    ]
    .into_iter()
    .enumerate()
    {
        let frame = 2 + index as u32 * 8;
        let (text, _) = painted_text_rect(&initial, label).expect("top row");
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame,
            vec![
                egui::Event::PointerMoved(text.center()),
                wheel(0.0, Source::Trackpad, Phase::Start),
                wheel(150.0, Source::Trackpad, Phase::Move),
            ],
        );
        let boundary = native_workspace_frame(&context, &mut workspace, size, frame + 1, vec![]);
        assert_eq!(
            painted_text_rect(&boundary, label).map(|(rect, _)| rect),
            Some(text)
        );
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame + 2,
            vec![
                wheel(0.0, Source::Trackpad, Phase::End),
                wheel(250.0, Source::Momentum, Phase::Move),
            ],
        );
        let momentum = native_workspace_frame(&context, &mut workspace, size, frame + 3, vec![]);
        assert_eq!(
            painted_text_rect(&momentum, label).map(|(rect, _)| rect),
            Some(text)
        );
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame + 4,
            vec![
                wheel(0.0, Source::Trackpad, Phase::Start),
                wheel(-10_000.0, Source::Trackpad, Phase::Move),
            ],
        );
        let boundary = native_workspace_frame(&context, &mut workspace, size, frame + 5, vec![]);
        let (last, clip) = painted_text_rect(&boundary, last_label).expect("last row");
        assert!(clip.intersects(last));
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame + 6,
            vec![
                wheel(0.0, Source::Trackpad, Phase::End),
                wheel(-250.0, Source::Momentum, Phase::Move),
            ],
        );
        let momentum = native_workspace_frame(&context, &mut workspace, size, frame + 7, vec![]);
        assert_eq!(
            painted_text_rect(&momentum, last_label).map(|(rect, _)| rect),
            Some(last)
        );
    }
}

#[test]
fn outline_spacing_stays_native_where_it_fits_and_keeps_levels_distinct_in_a_narrow_column() {
    let indent = |level, deepest, width| outline_indent(level, deepest, width, METRICS.list_icon);
    for depth in 0..=12 {
        assert_eq!(indent(depth, 12, 380.0), depth as f32 * METRICS.indent);
    }
    assert_eq!(indent(1, 1, 148.0), METRICS.indent);
    for width in [84.0, 148.0, 180.0] {
        let steps: Vec<_> = (0..=12).map(|d| indent(d, 24, width)).collect();
        assert!(steps.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(indent(24, 24, width), steps[12]);
        assert!(steps[12] + METRICS.list_icon + DISCLOSURE_WIDTH + 18.0 < width);
    }
}

#[test]
fn the_outline_keeps_short_names_legible_at_depth_in_a_compact_name_column() {
    let path = "Files/One/Sections/Two/Decoded/Three/Inner/Data.bin";
    let fixture = Fixture::new(path.as_bytes());
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::Outline, &context);
    finish_job(&mut workspace);
    workspace.auto_size_columns = false;
    workspace.column_widths[Column::Name as usize] = 148;
    for (i, _) in path.match_indices('/') {
        workspace.expanded_folders.insert(path[..=i].to_owned());
    }
    workspace.filter(&context);
    finish_job(&mut workspace);
    let frame = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(962.0, 641.0),
        0,
        vec![],
    );
    let (text, clip) =
        painted_text_rect(&frame, "Data.bin").expect("the complete basename in the row");
    assert!(clip.contains_rect(text), "{text:?} in {clip:?}");
    let (inner, _) = painted_text_rect(&frame, "Inner").expect("parent folder");
    assert!(
        inner.left() < text.left(),
        "a child still has its own level"
    );
}

#[test]
fn list_view_fits_archive_paths_for_files_with_the_same_basename() {
    let fixture = Fixture::new(b"unused.txt");
    let paths = [
        "Projects/2026/September/Report.txt",
        "Projects/2026/October/Report.txt",
    ];
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (paths[0].as_bytes(), b"first"),
            (paths[1].as_bytes(), b"second"),
        ]),
    )
    .unwrap();

    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::List, &context);
    finish_job(&mut workspace);
    let output = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1280.0, 800.0),
        0,
        vec![],
    );
    for path in paths {
        let (text, clip) =
            painted_text_rect(&output, path).expect("path painted in the Name column");
        assert!(
            clip.contains_rect(text),
            "List clipped {path:?} at {clip:?}: {text:?}"
        );
    }
}

#[test]
fn list_view_keeps_the_file_name_visible_when_the_parent_path_is_too_long() {
    let fixture = Fixture::new(b"unused.txt");
    let path = format!(
        "Projects/{}/Review/Report.txt",
        "Long folder name/".repeat(18).trim_end_matches('/')
    );
    fs::write(&fixture.path, stored_zip(path.as_bytes(), b"report")).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::List, &context);
    finish_job(&mut workspace);
    let output = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1280.0, 800.0),
        0,
        vec![],
    );
    let (text, clip) =
        painted_text_rect(&output, "Projects/…/Review/Report.txt").expect("shortened parent path");
    assert!(clip.contains_rect(text));
}

#[test]
fn the_modified_column_fits_an_exact_utc_time_in_a_real_archive_row() {
    use arcforge_core::archive::{
        CreateOptions, InputLimits, StreamLimits, create_archive, plan_new_archive_inputs,
    };

    let fixture = Fixture::new(b"original.txt");
    let source = fixture.directory.join("agenda.txt");
    fs::write(&source, b"agenda").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&source)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000))
        .unwrap();
    fs::remove_file(&fixture.path).unwrap();
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(&[source], &InputLimits::default(), &cancel).unwrap();
    create_archive(
        &inputs,
        &fixture.path,
        &CreateOptions::default(),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();

    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let size = egui::vec2(1280.0, 800.0);
    let first = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let second = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let time = arcforge_core::archive::ModifiedTime {
        utc_seconds: Some(1_000),
        dos_seconds: None,
    };
    let label = &time.in_zone(&local_zone()).unwrap();
    let (text, clip) = painted_text_rect(&second, label)
        .or_else(|| painted_text_rect(&first, label))
        .expect("the local time is painted in the archive row");
    assert!(
        clip.contains_rect(text),
        "{label} clips at {clip:?}: {text:?}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn native_files_search_stays_in_the_sidebar_and_out_of_archive_search() {
    use egui::Event;

    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_toolbar_attached(true);
    let size = egui::vec2(900.0, 622.0);
    for frame in 0..3 {
        native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
    }

    let (row, query, refresh) = workspace
        .native_files_controls()
        .expect("visible Files controls");
    assert!(row.width() > 89.0 && row.bottom() <= size.y);
    assert!(query.is_empty());
    assert!(!refresh);

    workspace.selected_place = Some(PathBuf::from("Downloads"));
    workspace.dispatch_command(
        WorkspaceCommand::FilesSearchQuery("archive.zip".into()),
        &context,
    );
    let (_, query, refresh) = workspace
        .native_files_controls()
        .expect("visible Files controls");
    assert_eq!(query, "archive.zip");
    assert!(refresh);
    assert!(workspace.query.is_empty());

    workspace.dispatch_command(WorkspaceCommand::FilesSearchQuery(String::new()), &context);
    assert!(workspace.favorites_query.is_empty());

    // Tab reaches the AppKit field from the workspace, and Tab, Shift-Tab and
    // Escape lead back into it (#711).
    let tab = Event::Key {
        key: egui::Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let reached = (0..20).any(|_| {
        native_workspace_frame(&context, &mut workspace, size, 3, vec![tab.clone()]);
        native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
        workspace.files_search_focus_pending
    });
    assert!(reached, "Tab asks for the native search field");
    workspace.try_focus_native_files_search(&context, || true);
    assert_eq!(context.memory(|memory| memory.focused()), None);
    let archive = PathBuf::from("archive.zip");
    workspace.favorites_rows = vec![files_row(
        &archive,
        "archive.zip",
        0,
        FavoritesRowKind::Archive,
    )];
    for from_files in [true, false] {
        // The host reports the field's focus before it moves the keyboard.
        workspace.set_native_text_editing(false);
        workspace.set_native_files_search_focused(false);
        if from_files {
            workspace.leave_native_control(NativeControl::FilesSearch, true, &context);
        } else {
            workspace.leave_search(&context);
        }
        native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
        native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
        assert_eq!(workspace.archive_receives_navigation(&context), !from_files);
        assert!(context.memory(|memory| memory.focused()).is_some());
    }
    workspace.dispatch_command(WorkspaceCommand::ToggleFavorites, &context);
    native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    native_workspace_frame(&context, &mut workspace, size, 4, vec![]);
    assert!(workspace.native_files_controls().is_none());
}

#[test]
fn files_search_shortcut_opens_the_sidebar_and_moves_text_focus() {
    use egui::{Event, Key, Modifiers};

    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_sidebar = false;
    workspace.show_desktop_toolbar = false;
    workspace.query = "guide".into();
    workspace.dispatch_command(WorkspaceCommand::FocusSearch, &context);

    let size = egui::vec2(900.0, 660.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let modifiers = Modifiers::COMMAND
        | if cfg!(target_os = "macos") {
            Modifiers::ALT
        } else {
            Modifiers::SHIFT
        };
    native_workspace_frame_with(
        &context,
        &mut workspace,
        size,
        2,
        archive_key(Key::F, modifiers),
        modifiers,
    );
    assert!(workspace.show_sidebar, "the shortcut must reveal Files");
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        3,
        vec![Event::Text("needle".into())],
    );
    assert_eq!(workspace.favorites_query, "needle");
    assert_eq!(workspace.query, "guide");
}

#[test]
fn files_search_edit_menu_is_available_before_opening_an_archive() {
    fn find_search(entries: &[MenuEntry]) -> (usize, bool) {
        let mut line = 0;
        for entry in entries {
            if let MenuEntry::Item {
                title,
                enabled,
                command: MenuCommand::Workspace(WorkspaceCommand::FocusFilesSearch),
                shortcut: Some(shortcut),
                ..
            } = entry
            {
                assert_eq!(title, "Search in Files");
                assert_eq!(shortcut.logical_key, egui::Key::F);
                assert!(shortcut.modifiers.command);
                assert_eq!(shortcut.modifiers.alt, cfg!(target_os = "macos"));
                assert_eq!(shortcut.modifiers.shift, !cfg!(target_os = "macos"));
                return (line, *enabled);
            }
            line += entry.lines();
        }
        panic!("Search in Files is missing from Edit");
    }

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        show_sidebar: false,
        ..ArchiveWorkspace::default()
    };
    let edit_entries = |workspace: &ArchiveWorkspace| {
        let MenuEntry::Submenu { title, entries, .. } = workspace.desktop_menus().remove(1) else {
            panic!("missing Edit menu");
        };
        assert_eq!(title, "Edit");
        entries
    };
    let entries = edit_entries(&workspace);
    let (line, enabled) = find_search(&entries);
    assert!(enabled);
    workspace.activate_desktop_menu(&entries, line, &context);
    assert!(workspace.show_sidebar);
    assert!(workspace.files_search_focus_pending);
    assert!(!workspace.show_search);

    workspace.favorite_label_edit = Some((0, "Renaming a location".into()));
    assert!(!find_search(&edit_entries(&workspace)).1);
}

#[test]
fn pane_shortcuts_move_from_the_archive_to_inspector_then_files() {
    use egui::{Event, Key, Modifiers, os::OperatingSystem};

    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    context.set_os(OperatingSystem::Windows);
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        2,
        archive_key(Key::F6, Modifiers::NONE),
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        3,
        archive_key(Key::ArrowDown, Modifiers::NONE),
    );
    assert_eq!(
        workspace.selection_count(),
        0,
        "arrow keys in the Inspector must not change the archive selection"
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        4,
        archive_key(Key::F6, Modifiers::NONE),
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        5,
        vec![Event::Text("needle".into())],
    );
    assert_eq!(workspace.favorites_query, "needle");
    assert!(workspace.query.is_empty());
    for frame_index in [6, 7] {
        native_workspace_frame_with(
            &context,
            &mut workspace,
            size,
            frame_index,
            archive_key(Key::F6, Modifiers::SHIFT),
            Modifiers::SHIFT,
        );
    }
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        8,
        archive_key(Key::ArrowDown, Modifiers::NONE),
    );
    assert_eq!(workspace.selection_count(), 1);
    assert_eq!(workspace.favorites_query, "needle");
}

#[test]
fn pane_commands_in_view_follow_pane_availability() {
    fn focus_commands(workspace: &ArchiveWorkspace) -> Vec<(String, bool)> {
        let MenuEntry::Submenu { entries, .. } = workspace.desktop_menus().remove(2) else {
            panic!("missing View menu");
        };
        entries
            .into_iter()
            .filter_map(|entry| match entry {
                MenuEntry::Item {
                    title,
                    enabled,
                    shortcut: Some(_),
                    ..
                } if title.starts_with("Focus ") => Some((title, enabled)),
                _ => None,
            })
            .collect()
    }

    let titles = ["Focus Previous Pane", "Focus Next Pane"].map(crate::new_archive::platform_case);
    let mut workspace = ArchiveWorkspace::default();
    assert_eq!(
        focus_commands(&workspace),
        titles.clone().map(|title| (title, true))
    );
    workspace.show_inspector = false;
    workspace.show_sidebar = false;
    assert_eq!(
        focus_commands(&workspace),
        titles.map(|title| (title, false))
    );
}

#[test]
fn pane_focus_skips_hidden_files_and_survives_inspector_opening() {
    use egui::{Key, Modifiers, os::OperatingSystem};

    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    context.set_os(OperatingSystem::Windows);
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_sidebar = false;
    workspace.show_inspector = false;
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    workspace.dispatch_command(WorkspaceCommand::ToggleInspector, &context);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        2,
        archive_key(Key::F6, Modifiers::NONE),
    );
    for frame_index in 3..6 {
        native_workspace_frame(&context, &mut workspace, size, frame_index, vec![]);
    }
    assert!(!workspace.archive_receives_navigation(&context));
    assert!(!workspace.show_sidebar);
    assert!(!context.text_edit_focused());

    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        6,
        archive_key(Key::F6, Modifiers::NONE),
    );
    assert!(workspace.focus_archive_pane_anchor(&context));
    assert!(!workspace.show_sidebar);
}

#[test]
fn the_focus_frame_of_the_archive_pane_leaves_its_texts_clear() {
    fn texts(shape: &egui::Shape, clip: egui::Rect, found: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(text) => found.push((
                text.galley.job.text.clone(),
                text.visual_bounding_rect().intersect(clip),
            )),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, clip, found)),
            _ => {}
        }
    }

    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_sidebar = false;
    workspace.show_inspector = false;
    workspace.pane_focus_requested = Some(pane_focus::Pane::Archive);
    let size = egui::vec2(1280.0, 800.0);
    let mut output = None;
    for frame_index in 1..4 {
        output = Some(native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame_index,
            vec![],
        ));
    }
    let output = output.unwrap();
    let frames: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect)
                if (rect.stroke.width - 1.5).abs() < f32::EPSILON
                    && rect.fill == egui::Color32::TRANSPARENT =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .collect();
    let [frame] = frames[..] else {
        panic!("one pane has the focus frame, not {frames:?}");
    };
    let mut found = Vec::new();
    for shape in &output.shapes {
        texts(&shape.shape, shape.clip_rect, &mut found);
    }
    assert!(found.iter().any(|(text, _)| text == "guide.txt"));
    for (text, rect) in found {
        if !text.trim().is_empty() && rect.is_positive() && frame.intersects(rect) {
            assert!(
                frame.shrink(1.5).contains_rect(rect),
                "the frame {frame:?} crosses {text:?} at {rect:?}"
            );
        }
    }
}

#[test]
fn repeated_pane_focus_command_does_not_restart_from_the_menu_bar() {
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = ArchiveWorkspace::default();
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    workspace.dispatch_command(WorkspaceCommand::FocusNextPane, &context);
    native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    assert!(!workspace.archive_receives_navigation(&context));
    // Both the titlebar menu and its popup can take focus before dispatch.
    context.memory_mut(|memory| memory.request_focus(egui::Id::unique("outside workspace")));
    workspace.dispatch_command(WorkspaceCommand::FocusNextPane, &context);
    native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        4,
        vec![egui::Event::Text("needle".into())],
    );
    assert_eq!(workspace.favorites_query, "needle");
}

#[test]
fn windows_text_size_reserves_the_files_pane_for_folder_names() {
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = ArchiveWorkspace {
        windows_workspace: true,
        sidebar_width: 180.0,
        favorites_rows: vec![FavoritesRow {
            root_id: egui::Id::NULL,
            path: PathBuf::from("Downloads"),
            label: "Downloads".into(),
            depth: 0,
            kind: FavoritesRowKind::Directory {
                expanded: true,
                count: Some(512),
            },
            status: None,
        }],
        ..Default::default()
    };
    workspace.set_native_toolbar_attached(true);
    let size = egui::vec2(1002., 641.);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let normal = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    assert!(painted_text_rect(&normal, "512").is_some());
    context.all_styles_mut(|s| {
        s.text_styles
            .insert(egui::TextStyle::Body, typography::regular(28.));
    });
    native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let enlarged = native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    assert!(painted_text_rect(&enlarged, "512").is_none());
    let (label, clip) = painted_text_rect(&enlarged, "Downloads").unwrap();
    assert!(clip.contains_rect(label));
}

#[test]
fn narrow_favorites_keeps_count_badges_inside_the_visible_right_gutter() {
    for width in [900.0, 1024.0] {
        let context = egui::Context::default();
        configure_style(&context);
        let mut workspace = ArchiveWorkspace {
            favorites_rows: vec![
                FavoritesRow {
                    root_id: egui::Id::NULL,
                    path: PathBuf::from("Downloads"),
                    label: "Downloads".into(),
                    depth: 0,
                    kind: FavoritesRowKind::Directory {
                        expanded: true,
                        count: Some(512),
                    },
                    status: None,
                },
                FavoritesRow {
                    root_id: egui::Id::NULL,
                    path: PathBuf::from("Downloads/nested"),
                    label: "Nested folder".into(),
                    depth: 8,
                    kind: FavoritesRowKind::Directory {
                        expanded: false,
                        count: None,
                    },
                    status: None,
                },
            ],
            favorites_content_width: 250.0,
            ..Default::default()
        };
        workspace.set_native_toolbar_attached(true);
        let size = egui::vec2(width, 622.0);
        for frame_index in 0..2 {
            native_workspace_frame(&context, &mut workspace, size, frame_index, vec![]);
        }
        let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
        let (badge, clip) = painted_text_rect(&output, "512").expect("actual count badge");
        assert!(
            clip.contains_rect(badge),
            "badge must remain fully visible at {width}: {badge:?}, {clip:?}"
        );
        assert!(
            badge.right() + 6.0 <= clip.right(),
            "badge needs a visible right gutter"
        );
        assert!(
            workspace.filesystem.is_none(),
            "the layout test performs no folder discovery"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn zoomed_toolbar_keeps_the_inspector_toggle_and_search_reachable() {
    let fixture = Fixture::new(b"Guide.txt");
    for width in [450.0, 600.0, 700.0, 900.0, 1280.0] {
        let context = egui::Context::default();
        configure_style(&context);
        let mut workspace = opened_workspace(&fixture, &context);
        let size = egui::vec2(width, 400.0);
        native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
        assert!(workspace.show_inspector);
        click_workspace(
            &context,
            &mut workspace,
            size,
            egui::pos2(width - 29.0, 30.0),
            egui::PointerButton::Primary,
            2,
        );
        assert!(
            !workspace.show_inspector,
            "the rightmost toggle must be on screen at {width} points"
        );

        let output = click_workspace(
            &context,
            &mut workspace,
            size,
            egui::pos2(width - 70.0, 30.0),
            egui::PointerButton::Primary,
            5,
        );
        assert!(
            workspace.show_search,
            "the search control beside it must be reachable at {width} points"
        );
        let (hint, clip) =
            painted_text_rect(&output, "Search archive").expect("visible search field");
        assert!(
            clip.expand(1.0).contains_rect(hint),
            "search hint {hint:?}, clip {clip:?} at {width} points"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn the_compact_toolbar_menu_opens_the_preview_in_a_short_window() {
    let fixture = Fixture::new(b"Guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_inspector = false;
    workspace.select_row(0, egui::Modifiers::NONE);
    let size = egui::vec2(450.0, 220.0);
    let initial = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let caption = painted_text_rect(&initial, &archive_label(&fixture.path))
        .expect("visible archive caption")
        .0;
    let output = click_workspace(
        &context,
        &mut workspace,
        size,
        egui::pos2(313.0, caption.center().y),
        egui::PointerButton::Primary,
        2,
    );
    let (label, clip) = painted_text_rect(
        &output,
        &crate::new_archive::platform_case("View Selected Item"),
    )
    .expect("compact menu preview action");
    assert!(clip.contains(label.center()));
    click_workspace(
        &context,
        &mut workspace,
        size,
        label.center(),
        egui::PointerButton::Primary,
        5,
    );
    assert!(workspace.show_inspector);
}

#[test]
fn zoomed_favorites_fits_single_line_heading_and_names() {
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = ArchiveWorkspace {
        favorites_rows: vec![
            FavoritesRow {
                root_id: egui::Id::NULL,
                path: PathBuf::from("Home"),
                label: "Home".into(),
                depth: 0,
                kind: FavoritesRowKind::Directory {
                    expanded: true,
                    count: Some(512),
                },
                status: None,
            },
            FavoritesRow {
                root_id: egui::Id::NULL,
                path: PathBuf::from("Home/Documents and downloads"),
                label: "Documents and downloads".into(),
                depth: 8,
                kind: FavoritesRowKind::Directory {
                    expanded: false,
                    count: None,
                },
                status: None,
            },
        ],
        favorites_content_width: 550.0,
        ..Default::default()
    };
    workspace.set_native_toolbar_attached(true);
    let wide = egui::vec2(1280.0, 400.0);
    native_workspace_frame(&context, &mut workspace, wide, 0, vec![]);
    let normal = native_workspace_frame(&context, &mut workspace, wide, 1, vec![]);
    let (home, clip) = painted_text_rect(&normal, "Home").expect("the wide Favorites row");
    native_workspace_frame(
        &context,
        &mut workspace,
        wide,
        2,
        vec![
            egui::Event::PointerMoved(egui::pos2(clip.center().x, home.center().y)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(-180.0, 0.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Trackpad,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let scrolled = native_workspace_frame(&context, &mut workspace, wide, 3, vec![]);
    let (shifted, _) = painted_text_rect(&scrolled, "Home").expect("the scrolled Favorites row");
    assert!(
        shifted.left() < home.left() - 10.0,
        "wide Favorites must scroll"
    );
    let output = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(450.0, 400.0),
        4,
        vec![],
    );
    let (heading, clip) = painted_text_rect(&output, "Files").expect("the Files heading");
    assert!(clip.contains_rect(heading));
    for (name, overflows) in [("Home", false), ("Documents and downloads", true)] {
        let (rect, clip) = painted_text_rect(&output, name).expect("a visible Favorites name");
        let fades = cfg!(target_os = "macos") && overflows;
        if fades {
            assert!(clip.contains(rect.left_top()));
            assert!(clip.contains(rect.left_bottom()));
            assert!(rect.right() > clip.right());
        } else {
            assert!(
                clip.contains_rect(rect),
                "{name} overflows the text lane: {rect:?}, {clip:?}"
            );
        }
        let galley = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.job.text == name => {
                    Some(&text.galley)
                }
                _ => None,
            })
            .expect("a Favorites text galley");
        assert_eq!(galley.rows.len(), 1);
        assert_eq!(galley.elided, overflows && !fades);
    }
    assert!(painted_text_rect(&output, "512").is_none());
}

#[test]
fn narrow_inspector_shows_metadata_disclosure_and_scrolls_expanded_details() {
    let fixture = Fixture::new(b"Photos/Color-study.png");
    let document = fixture.document();
    for size in [
        egui::vec2(900.0, 622.0),
        egui::vec2(1024.0, 622.0),
        egui::vec2(900.0, 440.0),
    ] {
        let context = egui::Context::default();
        configure_style(&context);
        let mut workspace = ArchiveWorkspace {
            document: Some(document.clone()),
            selected: Some(0),
            selected_entries: BTreeSet::from([0]),
            preview: Some(preview(0)),
            ..Default::default()
        };
        workspace.set_native_toolbar_attached(true);
        for frame_index in 0..2 {
            native_workspace_frame(&context, &mut workspace, size, frame_index, vec![]);
        }
        let mut output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
        let (_, clip) = painted_text_rect(&output, "PNG image").expect("ordinary Info property");
        if size.y >= 622.0 {
            let (header, clip) = painted_text_rect(&output, "Filename and archive metadata")
                .expect("metadata disclosure is painted");
            assert!(
                clip.contains_rect(header),
                "ordinary Info must show the whole disclosure at {size:?}: {header:?}, {clip:?}"
            );
        }
        let hover = clip.center();
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            3,
            vec![
                egui::Event::PointerMoved(hover),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -800.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        for frame_index in 4..7 {
            output = native_workspace_frame(&context, &mut workspace, size, frame_index, vec![]);
        }
        let (header, clip) = painted_text_rect(&output, "Filename and archive metadata")
            .expect("metadata disclosure after scrolling");
        assert!(
            clip.contains_rect(header),
            "short Info remains scrollable to the complete disclosure"
        );
        let click = header.center();
        for (frame_index, pressed) in [(7, true), (8, false)] {
            native_workspace_frame(
                &context,
                &mut workspace,
                size,
                frame_index,
                vec![
                    egui::Event::PointerMoved(click),
                    egui::Event::PointerButton {
                        pos: click,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        for frame_index in 9..12 {
            native_workspace_frame(&context, &mut workspace, size, frame_index, vec![]);
        }
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            12,
            vec![
                egui::Event::PointerMoved(hover),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -2000.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        for frame_index in 13..17 {
            output = native_workspace_frame(&context, &mut workspace, size, frame_index, vec![]);
        }
        let (last, clip) = painted_text_rect(&output, "Original entry comment (hex)")
            .expect("expanded metadata is reachable by scrolling");
        assert!(
            clip.contains_rect(last),
            "last metadata disclosure is fully reachable at {size:?}"
        );
        if workspace.uses_inspector_tabs() {
            workspace.inspector_tab = 1;
            let info = native_workspace_frame(&context, &mut workspace, size, 17, vec![]);
            assert!(painted_text_rect(&info, "CRC32").is_some());
        } else {
            let (checksum, _) =
                painted_text_rect(&output, "CRC32").expect("checksum remains visible");
            assert!(
                last.bottom() < checksum.top(),
                "metadata must stay above the checksum panel"
            );
        }
        assert_eq!(workspace.selected, Some(0));
        assert!(workspace.preview.is_some());
        assert!(workspace.worker.is_none());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_inspector_uses_compact_type_at_the_preview_reference_width() {
    fn collect<'a>(shape: &'a egui::Shape, texts: &mut Vec<&'a egui::epaint::TextShape>) {
        match shape {
            egui::Shape::Text(text) => texts.push(text),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, texts);
                }
            }
            _ => {}
        }
    }

    let fixture = Fixture::new(b"guide.txt");
    fs::write(
        &fixture.path,
        stored_zip(b"guide.txt", &vec![b'a'; 3_008_827]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.inspector_width = 296.0;

    let size = egui::vec2(1100.0, 620.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let mut texts = Vec::new();
    for shape in &output.shapes {
        collect(&shape.shape, &mut texts);
    }
    for (label, points, count) in [
        ("Archive info", 13.0, 1),
        ("Compressed", 11.0, 1),
        // The stored ZIP shows the same byte count in Size and Compressed.
        ("2.9 MiB (3,008,827 bytes)", 11.0, 2),
        ("Select an item to see its properties and preview.", 11.0, 1),
        ("Comment", 11.0, 1),
        ("Archive metadata", 11.0, 1),
        ("guide.txt", 13.0, 1),
    ] {
        let matches = texts.iter().filter(|text| text.galley.job.text == label);
        assert_eq!(matches.clone().count(), count, "{label:?}");
        for text in matches {
            for section in &text.galley.job.sections {
                assert_eq!(section.format.font_id.size, points, "{label:?}");
            }
            assert!(!text.galley.elided, "{label:?} is elided");
        }
    }
}

#[test]
fn narrow_archive_overview_wraps_its_heading_between_words() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    let document = workspace.document.clone().unwrap();
    let mut narrow_width = 0.0;
    let mut measure = context.run_ui(egui::RawInput::default(), |ui| {
        let measure = |size| {
            ui.painter()
                .layout_no_wrap(
                    "Archive".into(),
                    typography::semibold(size),
                    egui::Color32::WHITE,
                )
                .size()
                .x
        };
        narrow_width =
            (measure(typography::INSPECTOR_HEADING) + measure(typography::INSPECTOR_SECTION)) / 2.0;
    });
    measure.textures_delta.clear();

    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(narrow_width, 480.0),
            )),
            ..Default::default()
        },
        |ui| workspace.inspector_overview(ui, &document),
    );
    output.textures_delta.clear();
    let rows = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == "Archive info" => {
                Some(&text.galley.rows)
            }
            _ => None,
        })
        .expect("archive overview heading");
    let words: Vec<_> = rows
        .iter()
        .flat_map(|row| {
            row.text()
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(words, ["Archive", "info"]);
}

#[test]
fn select_all_previews_the_only_visible_file_without_reloading_it() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::SelectAll, &context);
    assert_eq!(workspace.selection_count(), 1);
    assert_eq!(
        workspace.selected,
        Some(0),
        "the Inspector must follow the only selected file"
    );
    finish_job(&mut workspace);
    assert!(workspace.preview.as_ref().is_some_and(|preview| {
        preview.preview.entry_id == 0 && preview.preview.crc32_verified
    }));
    let request = workspace.request;
    workspace.dispatch_command(WorkspaceCommand::SelectAll, &context);
    assert_eq!(
        workspace.request, request,
        "the current preview should be reused"
    );
    assert!(workspace.preview.is_some());
}

#[test]
fn empty_inspector_keeps_words_readable_in_a_narrow_pane() {
    for (width, expected) in [
        (75.0, "No archive"),
        (240.0, "Previews and file details appear here."),
    ] {
        let context = egui::Context::default();
        configure_style(&context);
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 160.0),
                )),
                ..Default::default()
            },
            ArchiveWorkspace::empty_inspector,
        );
        output.textures_delta.clear();
        let (text, clip) = painted_text_rect(&output, expected).unwrap_or_else(|| {
            panic!("the empty inspector should display {expected:?} at {width} points")
        });
        assert!(
            clip.contains_rect(text),
            "the empty hint should fit: {text:?}, {clip:?}"
        );
        let rows = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == expected => {
                    Some(&text.galley.rows)
                }
                _ => None,
            })
            .expect("the empty hint text rows");
        let painted_words = rows
            .iter()
            .flat_map(|row| {
                row.text()
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        assert_eq!(
            painted_words,
            expected.split_whitespace().collect::<Vec<_>>()
        );
    }
}

#[test]
fn empty_populated_and_error_workspaces_render_without_a_native_window() {
    let mut workspace = ArchiveWorkspace::default();
    let empty = frame(&mut workspace);
    assert!(empty.contains("Drop an archive here to open"));
    assert!(empty.contains(crate::STARTUP_ACTIONS[0]));
    assert!(empty.contains(crate::STARTUP_ACTIONS[1]));
    assert_eq!(workspace.native_startup_controls(), [None; 2]);
    assert!(empty.contains("Previews and file details appear here."));
    assert!(!workspace.toolbar_state().inspector_has_archive);
    for label in [
        "No files selected",
        "Path",
        "Kind",
        "Size",
        "Modified",
        "Hex",
    ] {
        assert!(!empty.lines().any(|text| text == label), "{label}");
    }
    assert!(!empty.contains("compress or extract"));
    let fixture = Fixture::new(b"folder/entry.txt");
    workspace.document = Some(fixture.document());
    assert!(workspace.toolbar_state().inspector_has_archive);
    workspace.rows = vec![ViewRow {
        column: None,
        entry: Some(0),
        folder: None,
        depth: 0,
        enclosed: 0,
    }];
    workspace.selected = Some(0);
    let text = frame(&mut workspace);
    assert!(text.contains("entry.txt"));
    assert!(text.contains("Path"));
    assert!(text.contains("folder"));
    assert!(text.contains("Attributes"));
    if workspace.uses_inspector_tabs() {
        workspace.inspector_tab = 1;
        assert!(frame(&mut workspace).contains("CRC32"));
        workspace.inspector_tab = 0;
    } else {
        assert!(text.contains("CRC32"));
    }
    assert!(text.contains("Load preview"));
    workspace.error = Some("Fixture archive is truncated".into());
    assert!(frame(&mut workspace).contains("Fixture archive is truncated"));
    assert!(
        workspace.worker.is_none(),
        "rendering existing state does not perform archive I/O"
    );
    assert!(
        workspace.filesystem.is_none(),
        "headless rendering does not discover or scan local folders"
    );
}

#[test]
fn drawn_startup_actions_match_in_size_and_capitalization() {
    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let mut workspace = ArchiveWorkspace::default();
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 480.0),
            )),
            ..Default::default()
        },
        |ui| workspace.empty_workspace(ui),
    );
    output.textures_delta.clear();
    let update = output.platform_output.accesskit_update.unwrap();
    let size = |label: &str| {
        update
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == egui::accesskit::Role::Button && node.label() == Some(label)
            })
            .and_then(|(_, node)| node.bounds())
            .map(|bounds| (bounds.width(), bounds.height()))
            .unwrap_or_else(|| panic!("{label} is a drawn button"))
    };
    let [open, create] = crate::STARTUP_ACTIONS;
    assert_eq!(size(open), size(create));
    // Windows writes both in sentence case; GNOME, KDE and macOS in title case.
    let title_case = !cfg!(windows);
    for label in crate::STARTUP_ACTIONS {
        let second = label.split(' ').nth(1).unwrap();
        assert_eq!(
            second.starts_with(char::is_uppercase),
            title_case,
            "{label}"
        );
    }
}

#[test]
fn short_portable_startup_keeps_the_drop_hint_and_archive_actions_visible() {
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = ArchiveWorkspace::default();
    // At 2.4× app zoom the toolbar, menu, status, and side panes leave
    // approximately this much space for the startup content at 900 × 660.
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(250.0, 174.0));
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        },
        |ui| workspace.empty_workspace(ui),
    );
    output.textures_delta.clear();
    for label in [
        "Drop an archive here to open",
        crate::STARTUP_ACTIONS[0],
        crate::STARTUP_ACTIONS[1],
    ] {
        let (text, clip) = painted_text_rect(&output, label)
            .unwrap_or_else(|| panic!("{label} must be painted at compact startup"));
        assert!(
            screen.intersect(clip).contains_rect(text),
            "{label} must fit in the startup area: {text:?}, {clip:?}"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_workspace_reserves_both_startup_buttons_only_without_an_archive() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_toolbar_attached(true);
    let size = egui::vec2(1280.0, 800.0);
    let empty = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let [open, create] = workspace.native_startup_controls();
    let open = open.expect("native Open Archive button");
    let create = create.expect("native New Archive button");
    let (label, _) = painted_text_rect(&empty, "Drop an archive here to open").unwrap();
    assert!(open.top() > label.bottom());
    assert!(create.top() > open.bottom());
    assert!((open.center().x - label.center().x).abs() <= 1.0);
    assert!((create.center().x - label.center().x).abs() <= 1.0);
    assert!(painted_text_rect(&empty, crate::STARTUP_ACTIONS[0]).is_none());
    assert!(painted_text_rect(&empty, crate::STARTUP_ACTIONS[1]).is_none());

    // 900 × 440 window at 2× UI zoom.
    workspace.set_native_titlebar_inset(32.0);
    let compact = egui::vec2(450.0, 220.0);
    native_workspace_frame(&context, &mut workspace, compact, 2, vec![]);
    let [open, create] = workspace.native_startup_controls();
    let open = open.expect("compact Open Archive button");
    let create = create.expect("compact New Archive button");
    assert!(create.top() > open.bottom());
    assert!(create.bottom() <= compact.y);

    let fixture = Fixture::new(b"guide.txt");
    workspace.document = Some(fixture.document());
    native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    assert_eq!(workspace.native_startup_controls(), [None; 2]);
}

#[test]
fn extraction_form_and_retained_output_report_render_without_filesystem_work() {
    let fixture = Fixture::new(b"entry.txt");
    let mut workspace = ArchiveWorkspace {
        document: Some(fixture.document()),
        selected: Some(0),
        selected_entries: BTreeSet::from([0]),
        ..Default::default()
    };
    choose_extraction_parent(&mut workspace, ExtractionScope::Selected);
    let brief = frame(&mut workspace);
    assert!(brief.contains("More Options"));
    assert!(!brief.contains("If a file exists"));
    workspace.extraction.expanded = true;
    let text = frame(&mut workspace);
    assert!(
        text.contains("Selected (1)"),
        "the extraction form must render its selected scope; rendered text:\n{text}"
    );
    assert!(text.contains("Extract 1 selected item"));
    assert!(!text.contains("1 selected items"));
    // One selected file goes directly into the chosen folder.
    assert_eq!(workspace.extraction.placement, Placement::ExistingDirectory);
    assert!(text.contains("If a file exists"));
    assert!(text.contains("Nothing is written while an existing item has no action"));
    assert!(text.contains("Extract"));
    workspace.extraction.placement = Placement::NewDirectory;
    let text = frame(&mut workspace);
    assert!(text.contains("The new folder must not exist yet"));
    assert!(!text.contains("If a file exists"));
    workspace.extraction.state = ExtractionState::Running {
        progress: None,
        cancel_requested: true,
    };
    let text = frame(&mut workspace);
    assert!(text.contains("Canceling extraction"));
    assert!(text.contains("Waiting for the worker"));
    assert!(
        !text.contains("0 of 0"),
        "checking with unknown totals must stay indeterminate"
    );
    let mut report = extraction_report(ExtractionStatus::Failed);
    report.directories_created = 1;
    report.error = Some(ArchiveError::InvalidArchive("CRC32 mismatch".into()));
    report.incomplete = Some(arcforge_core::archive::IncompleteExtractionEntry {
        entry_id: 0,
        path: "entry.txt".into(),
        bytes_written: 8,
        replacing: false,
    });
    workspace.extraction.state = ExtractionState::Finished(Ok(Box::new(report)));
    let text = frame(&mut workspace);
    assert!(text.contains("Extraction failed"));
    assert!(text.contains("1 file · 1 directory"));
    assert!(text.contains("new directory is retained"));
    assert!(text.contains("Incomplete file: entry.txt"));
    assert!(text.contains("CRC32 mismatch"));
    workspace.extraction.open = false;
    assert!(frame(&mut workspace).contains("Details"));
    assert!(
        matches!(workspace.extraction.state, ExtractionState::Finished(Ok(_))),
        "dismissing the result keeps its report available"
    );
    workspace.extraction.open = true;
    workspace.extraction.state = ExtractionState::Interrupted("worker disconnected".into());
    let text = frame(&mut workspace);
    assert!(text.contains("final output state is unknown"));
    assert!(!text.contains("No destination directory was created"));
    assert!(workspace.worker.is_none());
}

#[test]
fn storage_full_reports_render_failure_and_placement() {
    let fixture = Fixture::new(b"partial.bin");
    for (placement, replacing) in [
        (Placement::NewDirectory, false),
        (Placement::ExistingDirectory, false),
        (Placement::ExistingDirectory, true),
    ] {
        let ticket = Ticket {
            generation: 1,
            request: 1,
        };
        let mut workspace = ArchiveWorkspace {
            document: Some(fixture.document()),
            generation: ticket.generation,
            extraction: ExtractionDialog {
                placement,
                destination: fixture.directory.join("Output").join("partial"),
                state: ExtractionState::Running {
                    progress: None,
                    cancel_requested: false,
                },
                ..Default::default()
            },
            ..Default::default()
        };
        // A new directory is the destination itself; an existing folder is
        // the one that holds the suggested name.
        let folder = match placement {
            Placement::NewDirectory => fixture.directory.join("Output").join("partial"),
            Placement::ExistingDirectory => fixture.directory.join("Output"),
        };
        let mut report = extraction_report(ExtractionStatus::Failed);
        report.destination_created = placement == Placement::NewDirectory;
        report.entries_planned = 2;
        report.incomplete = Some(arcforge_core::archive::IncompleteExtractionEntry {
            entry_id: 1,
            path: "partial.bin".into(),
            bytes_written: 8,
            replacing,
        });
        let reason =
            std::io::Error::new(std::io::ErrorKind::StorageFull, "no space left on device");
        report.error = Some(ArchiveError::Io(reason.to_string()));

        workspace.apply_extraction_result(ticket, Ok(Completed::Extraction(Box::new(report))));

        assert!(workspace.current.is_none());
        assert!(workspace.extraction.open);
        assert!(workspace.status.starts_with("Extraction failed"));
        assert_eq!(
            workspace.status.contains("new directory"),
            placement == Placement::NewDirectory,
        );
        let text = frame(&mut workspace);
        assert!(text.contains("Extraction failed"), "{text}");
        assert!(text.contains(&native_path::display(&folder)), "{text}");
        assert_eq!(
            text.contains(&native_path::display(
                &fixture.directory.join("Output").join("partial")
            )),
            placement == Placement::NewDirectory,
            "{text}",
        );
        assert!(text.contains("1 of 2 planned entries completed"), "{text}");
        assert!(text.contains("Incomplete file: partial.bin"), "{text}");
        assert!(text.contains("8 bytes written to this file"), "{text}");
        assert!(text.contains("no space left on device"), "{text}");
        assert_eq!(
            text.contains("The new directory is retained"),
            placement == Placement::NewDirectory,
            "{text}",
        );
        if placement == Placement::ExistingDirectory {
            assert!(text.contains("Files written before the stop remain in the folder"));
            if replacing {
                assert!(text.contains("The file being replaced keeps its old content"));
            }
        }
        assert!(
            workspace.worker.is_none(),
            "displaying a report performs no I/O"
        );
    }
}

#[test]
fn native_extraction_form_leaves_workspace_keyboard_focus_intact() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        document: Some(fixture.document()),
        show_search: true,
        ..Default::default()
    };
    workspace.set_native_extraction_form_attached(true);
    let search = egui::Id::unique("archive_search");
    let size = egui::vec2(1100.0, 780.0);
    native_workspace_frame(&context, &mut workspace, size, 1, Vec::new());
    context.memory_mut(|memory| memory.request_focus(search));
    native_workspace_frame(&context, &mut workspace, size, 2, Vec::new());
    assert!(context.memory(|memory| memory.has_focus(search)));

    choose_extraction_parent(&mut workspace, ExtractionScope::All);
    assert!(workspace.extraction.open);
    native_workspace_frame(&context, &mut workspace, size, 3, Vec::new());
    native_workspace_frame(&context, &mut workspace, size, 4, Vec::new());

    assert!(context.memory(|memory| memory.top_modal_layer().is_none()));
    assert!(context.memory(|memory| memory.has_focus(search)));
}

#[test]
fn extraction_options_keep_keyboard_focus_inside_and_return_it_on_cancel() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = ArchiveWorkspace {
        document: Some(fixture.document()),
        show_search: true,
        ..Default::default()
    };
    let search = egui::Id::unique("archive_search");
    let mut frame_index = 0;
    let mut frame = |workspace: &mut ArchiveWorkspace,
                     command: Option<(egui::Key, egui::Modifiers)>| {
        frame_index += 1;
        let (events, modifiers) = command.map_or_else(
            || (Vec::new(), egui::Modifiers::NONE),
            |(key, modifiers)| {
                let events = [true, false].map(|pressed| egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers,
                });
                (events.to_vec(), modifiers)
            },
        );
        native_workspace_frame_with(
            &context,
            workspace,
            egui::vec2(1100.0, 780.0),
            frame_index,
            events,
            modifiers,
        )
        .platform_output
        .accesskit_update
        .expect("enabled accessibility tree")
    };
    frame(&mut workspace, None);
    context.memory_mut(|memory| memory.request_focus(search));
    frame(&mut workspace, None);
    assert!(context.memory(|memory| memory.has_focus(search)));

    choose_extraction_parent(&mut workspace, ExtractionScope::All);
    workspace.extraction.expanded = true;
    for _ in 0..3 {
        frame(&mut workspace, None);
    }
    let mut reached_continue = false;
    for modifiers in [egui::Modifiers::NONE, egui::Modifiers::SHIFT] {
        for _ in 0..12 {
            let update = frame(&mut workspace, Some((egui::Key::Tab, modifiers)));
            let focused = context.memory(|memory| memory.focused());
            if let Some(response) = focused.and_then(|id| context.read_response(id)) {
                assert_eq!(
                    response.layer_id.id,
                    egui::Id::unique("extraction_sheet"),
                    "Tab must keep focus inside the extraction options",
                );
            }
            reached_continue |= update
                .nodes
                .iter()
                .any(|(id, node)| *id == update.focus && node.label() == Some("Continue…"));
        }
    }
    assert!(reached_continue, "the keyboard must reach Continue");

    frame(
        &mut workspace,
        Some((egui::Key::O, egui::Modifiers::COMMAND)),
    );
    assert!(
        workspace.native_picker_request.is_none(),
        "Open Archive must not interrupt the extraction form",
    );
    assert!(!workspace.toolbar_state().can_open);

    frame(
        &mut workspace,
        Some((egui::Key::Escape, egui::Modifiers::NONE)),
    );
    frame(&mut workspace, None);
    assert!(!workspace.extraction.open);
    assert!(context.memory(|memory| memory.has_focus(search)));
    assert!(workspace.worker.is_none(), "Escape performs no extraction");
    assert!(workspace.toolbar_state().can_open);
    frame(
        &mut workspace,
        Some((egui::Key::O, egui::Modifiers::COMMAND)),
    );
    assert!(matches!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::OpenArchive)
    ));
}

#[test]
fn extraction_dialog_height_tracks_its_content_instead_of_the_viewport() {
    fn settled_rect(
        context: &egui::Context,
        workspace: &mut ArchiveWorkspace,
        viewport_height: f32,
    ) -> egui::Rect {
        // Auto-sized windows use the preceding frame's width for their title.
        // Three layout passes settle that feedback without a display or sleeps.
        for _ in 0..3 {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100.0, viewport_height),
                    )),
                    ..Default::default()
                },
                |_ui| workspace.extraction_window(context),
            );
            output.textures_delta.clear();
        }
        context
            .memory(|memory| memory.area_rect(egui::Id::unique("extraction_sheet")))
            .expect("the real extraction window has a measured rectangle")
    }

    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = ArchiveWorkspace {
        document: Some(fixture.document()),
        selected: Some(0),
        selected_entries: BTreeSet::from([0]),
        ..Default::default()
    };
    choose_extraction_parent(&mut workspace, ExtractionScope::Selected);
    let brief = settled_rect(&context, &mut workspace, 822.0);
    workspace.extraction.expanded = true;
    let editing = settled_rect(&context, &mut workspace, 822.0);
    assert!(
        brief.height() < editing.height(),
        "More Options must add the conflict controls"
    );
    // The form for an existing folder, with its conflict choices, is the
    // tallest; it still ends well above the bottom of the viewport.
    assert!(
        editing.height() < 560.0,
        "the form must not consume the remaining viewport: {editing:?}"
    );
    let editing_tall = settled_rect(&context, &mut workspace, 1200.0);
    assert!(
        (editing_tall.height() - editing.height()).abs() < 2.0,
        "extra viewport height must not expand the footer: before={editing:?}, after={editing_tall:?}"
    );

    workspace.extraction.state =
        ExtractionState::Finished(Ok(Box::new(extraction_report(ExtractionStatus::Completed))));
    let finished_tall = settled_rect(&context, &mut workspace, 1200.0);
    assert!(
        finished_tall.height() < 280.0,
        "a short result should stay compact: {finished_tall:?}"
    );
    assert!(
        finished_tall.height() + 40.0 < editing_tall.height(),
        "the same window must shrink when the form becomes a shorter result: form={editing_tall:?}, result={finished_tall:?}"
    );
    let finished = settled_rect(&context, &mut workspace, 822.0);
    assert!(
        (finished_tall.height() - finished.height()).abs() < 2.0,
        "result height follows its content at either viewport size"
    );
    assert!(
        workspace.worker.is_none(),
        "measuring the form performs no filesystem work"
    );
}

#[test]
fn narrow_preview_keeps_prepared_rows_on_one_line_and_scrolls_horizontally() {
    fn render(
        context: &egui::Context,
        workspace: &mut ArchiveWorkspace,
        time: f64,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(240.0, 320.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                workspace.preview_view(ui, PreviewDisplay::Switchable);
            },
        );
        output.textures_delta.clear();
        output
    }

    fn row_layout(shape: &egui::epaint::Shape, expected: &str) -> Option<(usize, f32, egui::Pos2)> {
        match shape {
            egui::epaint::Shape::Text(value) if value.galley.job.text == expected => Some((
                value.galley.rows.len(),
                value.galley.rect.width(),
                value.pos,
            )),
            egui::epaint::Shape::Vec(shapes) => {
                shapes.iter().find_map(|shape| row_layout(shape, expected))
            }
            _ => None,
        }
    }

    for hex in [false, true] {
        let context = egui::Context::default();
        let prepared = PreparedPreview::new(
            EntryPreviewPayload {
                entry_id: 0,
                bytes: Arc::new(vec![b'x'; 200]),
                crc32_verified: true,
            },
            None,
            None,
            &CancellationToken::new(),
        )
        .expect("long preview fixture");
        let expected = if hex {
            prepared.hex_row(0)
        } else {
            prepared
                .text_rows
                .as_ref()
                .expect("UTF-8 preview")
                .range(&prepared.preview.bytes, 0..1)
                .next()
                .unwrap()
                .to_owned()
        };
        let mut workspace = ArchiveWorkspace {
            preview: Some(prepared),
            preview_hex: hex,
            ..Default::default()
        };
        let first = render(&context, &mut workspace, 0.0, vec![]);
        let (rows, width, origin) = first
            .shapes
            .iter()
            .find_map(|shape| row_layout(&shape.shape, &expected))
            .expect("preview row is painted");
        assert_eq!(
            rows, 1,
            "prepared rows must keep the virtualized row height"
        );
        assert!(
            width > 240.0,
            "long content extends past the narrow viewport"
        );
        let _wheel_frame = render(
            &context,
            &mut workspace,
            1.0 / 60.0,
            vec![
                egui::Event::PointerMoved(origin + egui::vec2(10.0, 5.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::Vec2::ZERO,
                    phase: egui::TouchPhase::Start,
                    source: egui::MouseWheelSource::Trackpad,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(-90.0, 0.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Trackpad,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        // ScrollArea consumes wheel input after laying out its content; inspect the next frame.
        let scrolled = render(&context, &mut workspace, 2.0 / 60.0, vec![]);
        let (scrolled_rows, _, scrolled_origin) = scrolled
            .shapes
            .iter()
            .find_map(|shape| row_layout(&shape.shape, &expected))
            .expect("preview row remains painted after scrolling");
        assert_eq!(scrolled_rows, 1);
        assert!(
            scrolled_origin.x < origin.x,
            "wide preview can scroll horizontally: hex={hex}, width={width}, before={origin:?}, after={scrolled_origin:?}"
        );
    }
}
fn complete_listing_picker(
    workspace: &mut ArchiveWorkspace,
    context: &egui::Context,
    path: Option<PathBuf>,
) {
    let purpose = workspace
        .native_picker_request
        .take()
        .expect("native Save picker requested");
    assert_eq!(purpose, NativePickerPurpose::ExportListing);
    let (mut picker, result) = controlled_picker(workspace.generation, context);
    picker.purpose = purpose;
    workspace.native_picker = Some(picker);
    result.send(path).unwrap();
    workspace.poll_native_picker(context);
}

#[test]
#[cfg(target_os = "macos")]
fn listing_mac_resolves_a_staged_folder_once_and_keeps_each_order() {
    let fixture = Fixture::new(b"unused.txt");
    let original = stored_zip_entries(&[
        (b"Cherry.txt", b"one"),
        (b"Pairs/Grapes.txt", b"two"),
        (b"Apple.txt", b"three"),
        (b"Pairs/Berry.txt", b"four"),
    ]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let folder = workspace
        .rows
        .iter()
        .position(|row| row.folder.is_some())
        .unwrap();
    workspace.select_row(folder, egui::Modifiers::NONE);
    workspace.begin_inline_rename(&context);
    workspace.inline_rename.as_mut().unwrap().text = "Plums".into();
    workspace.finish_inline_rename(&context, true);
    finish_job(&mut workspace);
    assert!(workspace.selected_folders.contains("Plums/"));
    // A selected child inside the selected parent still contributes once.
    workspace.selected_entries.insert(1);
    for (scope, format, ids) in [
        (ListingScope::Selection, ListingFormat::Csv, &[1, 3][..]),
        (ListingScope::CurrentView, ListingFormat::Text, &[2, 0]),
        (ListingScope::Archive, ListingFormat::Csv, &[0, 1, 2, 3]),
    ] {
        workspace.dispatch_command(WorkspaceCommand::ExportListing { scope, format }, &context);
        finish_job(&mut workspace);
        let prepared = workspace.listing.prepared.as_ref().unwrap();
        assert_eq!(prepared.request(scope).entry_ids, ids, "{scope:?}");
        assert!(workspace.listing_picker_title().contains("staged names"));
        let path = fixture
            .directory
            .join(format!("{}.{}", scope.as_str(), format.extension()));
        complete_listing_picker(&mut workspace, &context, Some(path.clone()));
        finish_job(&mut workspace);
        let written = fs::read_to_string(path).unwrap();
        assert!(!written.contains("Pairs/"));
        assert_eq!(
            written.contains("Plums/Berry.txt"),
            scope != ListingScope::CurrentView
        );
        assert_eq!(
            workspace.listing.report.as_ref().unwrap().records,
            ids.len()
        );
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
    }
}

#[test]
fn listing_scopes_use_shared_properties_and_preserve_staged_names() {
    let fixture = Fixture::new(b"replaced.txt");
    let original = stored_zip_entries(&[
        (b"keep.txt", b"1"),
        (b"folder/a.txt", b"22"),
        (b"folder/b.txt", b"333"),
        (b"drop.txt", b"4444"),
    ]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let folder = workspace
        .rows
        .iter()
        .position(|row| row.folder.is_some())
        .unwrap();
    workspace.select_row(folder, egui::Modifiers::NONE);
    workspace.dispatch_command(
        WorkspaceCommand::ExportListing {
            scope: ListingScope::Selection,
            format: ListingFormat::Csv,
        },
        &context,
    );
    finish_job(&mut workspace);
    let prepared = workspace.listing.prepared.as_ref().unwrap();
    assert_eq!(prepared.properties.archive.records, 4);
    assert_eq!(prepared.properties.archive.original_bytes, 10);
    assert_eq!(prepared.properties.selection.records, 2);
    assert_eq!(prepared.properties.selection.original_bytes, 5);
    #[cfg(target_os = "macos")]
    {
        let message = workspace.listing_picker_title();
        assert!(message.contains("selection (CSV)"), "{message}");
        assert!(message.contains("2 records"), "{message}");
        assert!(message.contains("folder contents once"), "{message}");
    }
    let selected = prepared.request(arcforge_core::archive::ListingScope::Selection);
    assert_eq!(selected.entry_ids, [1, 2]);
    let current = prepared.request(arcforge_core::archive::ListingScope::CurrentView);
    assert_eq!(current.entry_ids.len(), 2); // the collapsed inferred folder is not a stored record
    let all = prepared.request(arcforge_core::archive::ListingScope::Archive);
    assert_eq!(all.entry_ids, [0, 1, 2, 3]);
    let shared = arcforge_core::archive::archive_properties(
        &prepared.document.snapshot,
        &BTreeSet::new(),
        &BTreeSet::from([1, 2]),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(prepared.properties, shared);
    let destination = fixture.directory.join("selection.csv");
    complete_listing_picker(&mut workspace, &context, Some(destination.clone()));
    assert!(!workspace.toolbar_state().can_open);
    finish_job(&mut workspace);
    assert_eq!(workspace.listing.report.as_ref().unwrap().records, 2);
    let text = fs::read_to_string(&destination).unwrap();
    assert!(text.contains("folder/a.txt"));
    assert!(!text.contains("keep.txt"));
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert!(workspace.toolbar_state().can_export_listing);

    let document = workspace.document.as_ref().unwrap().clone();
    workspace.edit(
        super::edits::EditAction::Delete {
            ids: BTreeSet::from([3]),
            folders: BTreeSet::new(),
            staged: BTreeSet::new(),
        },
        &context,
    );
    finish_job(&mut workspace);
    workspace.edit(
        super::edits::EditAction::Rename {
            key: RowKey::Entry(0),
            name: "renamed.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    assert!(!Arc::ptr_eq(
        &document,
        workspace.document.as_ref().unwrap()
    ));
    workspace.dispatch_command(
        WorkspaceCommand::ExportListing {
            scope: ListingScope::Archive,
            format: ListingFormat::Text,
        },
        &context,
    );
    finish_job(&mut workspace);
    let request = workspace
        .listing
        .prepared
        .as_ref()
        .unwrap()
        .request(arcforge_core::archive::ListingScope::Archive);
    assert_eq!(request.entry_ids, [0, 1, 2]);
    assert!(request.staged_changes);
    #[cfg(target_os = "macos")]
    {
        let message = workspace.listing_picker_title();
        assert!(message.contains("full archive (Text)"), "{message}");
        assert!(message.contains("3 records in archive order"), "{message}");
        assert!(
            message.contains("staged names") && message.contains("deletions"),
            "{message}"
        );
    }
    let staged_output = fixture.directory.join("staged.txt");
    complete_listing_picker(&mut workspace, &context, Some(staged_output.clone()));
    finish_job(&mut workspace);
    assert_eq!(
        workspace.listing.report.as_ref().unwrap().format,
        ListingFormat::Text
    );
    let text = fs::read_to_string(staged_output).unwrap();
    assert!(text.contains("renamed.txt"));
    assert!(!text.contains("drop.txt"));
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn listing_exports_reject_changed_sources_and_leave_destination_untouched() {
    let fixture = Fixture::new(b"file.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(
        WorkspaceCommand::ExportListing {
            scope: ListingScope::Archive,
            format: ListingFormat::Csv,
        },
        &context,
    );
    finish_job(&mut workspace);
    fs::write(&fixture.path, b"replaced").unwrap();
    let destination = fixture.directory.join("listing.csv");
    complete_listing_picker(&mut workspace, &context, Some(destination.clone()));
    finish_job(&mut workspace);
    assert!(workspace.source_changed);
    assert!(!destination.exists());
    assert!(workspace.listing.report.is_none());
    assert!(!workspace.toolbar_state().can_export_listing);
}

#[test]
fn cancelling_listing_preparation_does_not_open_a_picker_and_allows_a_new_request() {
    let fixture = Fixture::new(b"file.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().unwrap();
    let command = WorkspaceCommand::ExportListing {
        scope: ListingScope::Archive,
        format: ListingFormat::Csv,
    };
    workspace.dispatch_command(command.clone(), &context);
    assert!(workspace.current.is_some());
    assert!(workspace.listing.preparing);
    assert!(workspace.native_picker_request.is_none());
    // Cancel before polling the worker, including a result already in its queue.
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    assert!(workspace.current.is_none());
    assert!(!workspace.listing.preparing);
    assert!(workspace.listing.prepared.is_none());
    assert!(workspace.native_picker_request.is_none());
    assert!(workspace.toolbar_state().can_export_listing);
    assert!(Arc::ptr_eq(&document, workspace.document.as_ref().unwrap()));

    workspace.dispatch_command(command, &context);
    finish_job(&mut workspace);
    assert!(!workspace.listing.preparing);
    assert!(workspace.listing.prepared.is_some());
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::ExportListing)
    );
    workspace.close(&egui::Context::default());
    assert!(workspace.document.is_none());
    assert!(workspace.listing.prepared.is_none());
    assert!(workspace.native_picker_request.is_none());
    assert!(workspace.toolbar_state().can_open);
}

#[test]
fn native_listing_commands_freeze_scope_format_and_discard_cancelled_or_stale_pickers() {
    let fixture = Fixture::new(b"first.txt");
    let replacement = Fixture::new(b"second.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    assert!(!workspace.toolbar_state().can_export_listing_selection);
    workspace.dispatch_command(
        WorkspaceCommand::ExportListing {
            scope: ListingScope::Selection,
            format: ListingFormat::Csv,
        },
        &context,
    );
    assert!(workspace.current.is_none());
    assert!(workspace.native_picker_request.is_none());
    workspace.selected_entries.insert(0);
    assert!(workspace.toolbar_state().can_export_listing_selection);
    for scope in [
        ListingScope::Archive,
        ListingScope::CurrentView,
        ListingScope::Selection,
    ] {
        for format in [ListingFormat::Csv, ListingFormat::Text] {
            workspace.dispatch_command(WorkspaceCommand::ExportListing { scope, format }, &context);
            finish_job(&mut workspace);
            assert_eq!(workspace.listing.scope, scope);
            assert_eq!(workspace.listing.format, format);
            #[cfg(target_os = "macos")]
            if scope == ListingScope::CurrentView {
                let message = workspace.listing_picker_title();
                assert!(message.contains("1 record in display order"), "{message}");
                assert!(!message.contains("staged names"), "{message}");
            }
            assert_eq!(
                workspace
                    .listing
                    .prepared
                    .as_ref()
                    .unwrap()
                    .request(scope)
                    .entry_ids,
                [0]
            );
            assert!(!workspace.toolbar_state().can_export_listing);
            workspace.dispatch_command(
                WorkspaceCommand::ExportListing {
                    scope: ListingScope::Archive,
                    format: ListingFormat::Csv,
                },
                &context,
            );
            assert_eq!(workspace.listing.scope, scope);
            assert_eq!(workspace.listing.format, format);
            complete_listing_picker(&mut workspace, &context, None);
            assert!(workspace.listing.prepared.is_none());
            assert!(workspace.current.is_none());
            assert!(workspace.toolbar_state().can_export_listing);
        }
    }
    workspace.dispatch_command(
        WorkspaceCommand::ExportListing {
            scope: ListingScope::Archive,
            format: ListingFormat::Csv,
        },
        &context,
    );
    finish_job(&mut workspace);
    let purpose = workspace.native_picker_request.take().unwrap();
    let (mut picker, result) = controlled_picker(workspace.generation, &context);
    picker.purpose = purpose;
    workspace.native_picker = Some(picker);
    workspace.open(replacement.path.clone(), &context);
    finish_job(&mut workspace);
    let current = workspace.document.clone().unwrap();
    let destination = fixture.directory.join("stale.csv");
    result.send(Some(destination.clone())).unwrap();
    workspace.poll_native_picker(&context);
    assert!(!destination.exists());
    assert!(workspace.listing.prepared.is_none());
    assert!(workspace.current.is_none());
    assert!(Arc::ptr_eq(&current, workspace.document.as_ref().unwrap()));
    assert_eq!(current.snapshot.path(), replacement.path);
    assert!(workspace.toolbar_state().can_export_listing);
}

fn moving_workspace(fixture: &Fixture, context: &egui::Context) -> ArchiveWorkspace {
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"notes.txt", b"notes"),
            (b"Docs/guide.txt", b"guide"),
            (b"Docs/Images/logo.png", b"logo"),
            (b"Archive/old.txt", b"old"),
        ]),
    )
    .unwrap();
    opened_workspace(fixture, context)
}

fn entry_name(workspace: &ArchiveWorkspace, id: EntryId) -> String {
    workspace
        .document
        .as_ref()
        .unwrap()
        .entry(id)
        .unwrap()
        .name
        .display
        .clone()
}

#[test]
fn dragging_a_row_onto_a_folder_row_stages_the_move() {
    assert_drag_drop_release(false, DragRelease::MoveInside);
}

#[test]
fn drag_release_before_pointer_exit_uses_the_release_target() {
    assert_drag_drop_release(true, DragRelease::MoveInside);
}

#[test]
fn drag_release_outside_cannot_drop_after_later_motion_over_a_folder() {
    assert_drag_drop_release(true, DragRelease::Outside);
}

#[test]
fn drag_copy_before_pointer_exit_uses_the_release_modifier() {
    assert_drag_drop_release(true, DragRelease::CopyInside);
}

enum DragRelease {
    MoveInside,
    CopyInside,
    Outside,
}

fn assert_drag_drop_release(pointer_leaves: bool, release: DragRelease) {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = moving_workspace(&fixture, &context);
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let source = painted_text_rect(&output, "notes.txt")
        .expect("file row")
        .0
        .center();
    let target = painted_row_rect(&output, "Archive")
        .expect("folder row")
        .0
        .center();
    let mut frame = 1;
    let mut send = |workspace: &mut ArchiveWorkspace, events: Vec<egui::Event>| {
        native_workspace_frame(&context, workspace, size, frame, events);
        frame += 1;
    };
    send(
        &mut workspace,
        vec![
            egui::Event::PointerMoved(source),
            egui::Event::PointerButton {
                pos: source,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    for step in 1..=4 {
        send(
            &mut workspace,
            vec![egui::Event::PointerMoved(
                source.lerp(target, step as f32 / 4.0),
            )],
        );
    }
    assert!(
        egui::DragAndDrop::has_payload_of_type::<moving::MovePayload>(&context),
        "the drag did not start"
    );
    assert_eq!(
        workspace.selection_count(),
        1,
        "the dragged row is selected"
    );
    let release_inside = !matches!(release, DragRelease::Outside);
    let copy = matches!(release, DragRelease::CopyInside);
    let release_pos = if release_inside {
        target
    } else {
        egui::pos2(size.x + 1.0, target.y)
    };
    let modifiers = if copy {
        if cfg!(target_os = "macos") {
            egui::Modifiers::ALT
        } else {
            egui::Modifiers::CTRL
        }
    } else {
        egui::Modifiers::NONE
    };
    let mut events = vec![egui::Event::PointerButton {
        pos: release_pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers,
    }];
    if !release_inside {
        events.push(egui::Event::PointerMoved(target));
    }
    if copy {
        events.push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    }
    if pointer_leaves {
        events.push(egui::Event::PointerGone);
    }
    send(&mut workspace, events);
    send(&mut workspace, vec![]);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!egui::DragAndDrop::has_any_payload(&context));
    let expected = if release_inside && !copy {
        "Archive/notes.txt"
    } else {
        "notes.txt"
    };
    assert_eq!(entry_name(&workspace, 0), expected);
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .edits
            .files()
            .copied
            .contains_key("Archive/notes.txt"),
        copy
    );
    assert_eq!(workspace.toolbar_state().can_undo, release_inside);
}

#[test]
fn moving_a_file_and_a_folder_is_one_undo_step_and_keeps_identity() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    assert!(workspace.toolbar_state().can_move);
    workspace.move_items(
        vec![RowKey::Entry(0), RowKey::Folder("Docs/".into())],
        "Archive".into(),
        &context,
    );
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(entry_name(&workspace, 0), "Archive/notes.txt");
    assert_eq!(entry_name(&workspace, 2), "Archive/Docs/Images/logo.png");
    assert!(workspace.has_staged_edits());

    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 0), "notes.txt");
    assert_eq!(entry_name(&workspace, 2), "Docs/Images/logo.png");
    assert!(!workspace.has_staged_edits());
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 1), "Archive/Docs/guide.txt");
}

#[test]
fn the_open_folder_follows_a_moved_folder() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.navigate(Some("Docs/Images/".into()), &context);
    finish_job(&mut workspace);
    workspace.move_items(
        vec![RowKey::Folder("Docs/".into())],
        "Archive".into(),
        &context,
    );
    finish_job(&mut workspace);
    assert_eq!(workspace.folder.as_deref(), Some("Archive/Docs/Images/"));
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.folder.as_deref(), Some("Docs/Images/"));
}

#[test]
fn cut_and_paste_move_the_selection_into_the_selected_folder() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.selected_entries = BTreeSet::from([0]);
    workspace.selected = Some(0);
    workspace.dispatch_command(WorkspaceCommand::Cut, &context);
    assert!(workspace.has_clipboard_items());
    assert!(
        workspace.status.starts_with("Cut 1 item."),
        "{}",
        workspace.status
    );
    // Nothing moves until Paste; the destination is the selected folder.
    assert!(!workspace.has_staged_edits());
    workspace.selected_entries.clear();
    workspace.selected = None;
    workspace.selected_folders = BTreeSet::from(["Archive/".to_owned()]);
    assert!(workspace.paste_items(Some("notes.txt"), &context));
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 0), "Archive/notes.txt");
    assert!(!workspace.has_clipboard_items());
    // Without a cut, Paste is left to text fields.
    assert!(!workspace.paste_items(Some("notes.txt"), &context));
}

#[test]
fn a_folder_dragged_onto_its_own_subfolder_is_not_dropped() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.toggle_folder("Docs/".into(), &context);
    finish_job(&mut workspace);
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let source = painted_text_rect(&output, "Docs")
        .expect("folder row")
        .0
        .center();
    let target = painted_text_rect(&output, "Images")
        .expect("subfolder row")
        .0
        .center();
    let mut events = vec![vec![
        egui::Event::PointerMoved(source),
        egui::Event::PointerButton {
            pos: source,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ]];
    events.extend((1..=4).map(|step| {
        vec![egui::Event::PointerMoved(
            source.lerp(target, step as f32 / 4.0),
        )]
    }));
    events.push(vec![egui::Event::PointerButton {
        pos: target,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    events.push(vec![]);
    for (frame, events) in (1..).zip(events) {
        native_workspace_frame(&context, &mut workspace, size, frame, events);
    }
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!workspace.has_staged_edits());
}

#[test]
fn pasting_right_after_cutting_a_folder_keeps_it_out_of_itself() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.selected_folders = BTreeSet::from(["Docs/".to_owned()]);
    workspace.dispatch_command(WorkspaceCommand::Cut, &context);
    // The cut folder is still selected; the open folder (the root) is the
    // destination, where it already is.
    assert!(workspace.paste_items(Some("Docs/"), &context));
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!workspace.has_staged_edits());
}

#[test]
fn cut_items_follow_a_rename_and_wait_while_moving_is_unavailable() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.selected_folders = BTreeSet::from(["Docs/".to_owned()]);
    workspace.dispatch_command(WorkspaceCommand::Cut, &context);
    workspace.edit(
        super::edits::EditAction::Rename {
            key: RowKey::Folder("Docs/".into()),
            name: "Manuals".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 1), "Manuals/guide.txt");
    workspace.selected_folders = BTreeSet::from(["Archive/".to_owned()]);
    workspace.source_changed = true;
    assert!(workspace.paste_items(Some("Docs/"), &context));
    assert!(
        workspace.has_clipboard_items(),
        "a refused Paste keeps the cut items"
    );
    assert!(workspace.status.starts_with("Paste is not available"));
    workspace.source_changed = false;
    assert!(workspace.paste_items(Some("Docs/"), &context));
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(entry_name(&workspace, 1), "Archive/Manuals/guide.txt");
    assert_eq!(entry_name(&workspace, 2), "Archive/Manuals/Images/logo.png");
}

#[test]
fn a_folder_moved_into_itself_stages_nothing_and_says_why() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.move_items(
        vec![RowKey::Folder("Docs/".into())],
        "Docs/Images".into(),
        &context,
    );
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits());
    let error = workspace.error.as_deref().unwrap_or_default();
    assert!(error.contains("into itself"), "{error}");
}

mod new_folder {
    use super::*;

    /// The platform file manager's names for a first and a second new folder.
    fn default_names() -> (&'static str, &'static str) {
        if cfg!(target_os = "macos") {
            ("untitled folder", "untitled folder 2")
        } else if cfg!(target_os = "windows") {
            ("New folder", "New folder (2)")
        } else {
            ("Untitled Folder", "Untitled Folder 2")
        }
    }

    fn staged(workspace: &ArchiveWorkspace) -> Vec<String> {
        workspace
            .document
            .as_ref()
            .unwrap()
            .edits
            .new_folders()
            .iter()
            .map(|folder| folder.to_string())
            .collect()
    }

    /// Run New Folder and the frame after it, which opens the name editor.
    fn new_folder(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
        workspace.dispatch_command(WorkspaceCommand::NewFolder, context);
        finish_job(workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let folder = workspace.created_folder.take().expect("a created folder");
        workspace.name_created_folder(&folder, context);
    }

    fn row_paths(workspace: &ArchiveWorkspace) -> Vec<String> {
        let document = workspace.document.as_ref().unwrap();
        workspace
            .rows
            .iter()
            .map(|row| row_full_path(document, *row))
            .collect()
    }

    #[test]
    fn new_folder_is_selected_named_undone_and_saved() {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = moving_workspace(&fixture, &context);
        let records = workspace
            .document
            .as_ref()
            .unwrap()
            .properties
            .archive
            .records;
        let (first, _) = default_names();
        assert!(workspace.toolbar_state().can_new_folder);
        workspace.selected_folders = BTreeSet::from(["Docs/".to_owned()]);
        new_folder(&mut workspace, &context);

        let created = format!("Docs/{first}/");
        assert_eq!(staged(&workspace), std::slice::from_ref(&created));
        assert!(workspace.expanded_folders.contains("Docs/"));
        assert!(row_paths(&workspace).contains(&created));
        assert_eq!(
            workspace.selected_folders,
            BTreeSet::from([created.clone()])
        );
        let editor = workspace.inline_rename.as_ref().expect("name editor");
        assert_eq!(editor.key, RowKey::Folder(created.clone()));
        assert_eq!(editor.text, first);
        assert!(workspace.toolbar_state().dirty);

        workspace.inline_rename = None;
        workspace.edit(
            super::super::edits::EditAction::Rename {
                key: RowKey::Folder(created),
                name: "Reports".into(),
            },
            &context,
        );
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        assert_eq!(staged(&workspace), ["Docs/Reports/"]);
        assert_eq!(
            workspace.selected_folders,
            BTreeSet::from(["Docs/Reports/".to_owned()])
        );

        // Undo removes the name, then the folder; Redo brings both back.
        for expected in [vec![format!("Docs/{first}/")], vec![]] {
            workspace.dispatch_command(WorkspaceCommand::Undo, &context);
            finish_job(&mut workspace);
            assert_eq!(staged(&workspace), expected);
        }
        assert!(!workspace.has_staged_edits());
        for _ in 0..2 {
            workspace.dispatch_command(WorkspaceCommand::Redo, &context);
            finish_job(&mut workspace);
        }
        assert_eq!(staged(&workspace), ["Docs/Reports/"]);
        // Archive info counts the directory record the save writes.
        let entries = |workspace: &ArchiveWorkspace| {
            crate::archive_entries(workspace.document.as_ref().unwrap())
        };
        assert_eq!(entries(&workspace), records + 1);

        workspace.dispatch_command(WorkspaceCommand::Save, &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        assert_eq!(workspace.status, "Saved fixture.zip · 1 new folder");
        assert_eq!(entries(&workspace), records + 1);
        let saved = fixture.document();
        let folder = saved.snapshot.entries.last().unwrap();
        assert_eq!(folder.name.display, "Docs/Reports/");
        assert!(folder.is_directory);
        assert!(!workspace.has_staged_edits());
    }

    #[test]
    fn a_second_new_folder_takes_the_next_default_name_and_shows_in_flat_view() {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = moving_workspace(&fixture, &context);
        let (first, second) = default_names();
        new_folder(&mut workspace, &context);
        workspace.inline_rename = None;
        workspace.selected_folders.clear();
        new_folder(&mut workspace, &context);
        assert_eq!(
            staged(&workspace).into_iter().collect::<BTreeSet<_>>(),
            BTreeSet::from([format!("{first}/"), format!("{second}/")])
        );
        assert_eq!(
            workspace
                .inline_rename
                .as_ref()
                .map(|editor| editor.text.as_str()),
            Some(second)
        );
        workspace.inline_rename = None;
        workspace.dispatch_command(WorkspaceCommand::ViewFlat, &context);
        finish_job(&mut workspace);
        let rows = row_paths(&workspace);
        assert!(rows.contains(&format!("{second}/")), "{rows:?}");
        // A search that matches only the new folder still lists it.
        workspace.dispatch_command(WorkspaceCommand::SearchQuery(second.into()), &context);
        finish_job(&mut workspace);
        assert_eq!(row_paths(&workspace), [format!("{second}/")]);
    }

    #[test]
    fn deleting_or_moving_a_folder_takes_its_new_folders_along() {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = moving_workspace(&fixture, &context);
        let (first, _) = default_names();
        workspace.selected_folders = BTreeSet::from(["Docs/".to_owned()]);
        new_folder(&mut workspace, &context);
        workspace.inline_rename = None;

        workspace.move_items(
            vec![RowKey::Folder("Docs/".into())],
            "Archive".into(),
            &context,
        );
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        assert_eq!(staged(&workspace), [format!("Archive/Docs/{first}/")]);

        workspace.selected_entries.clear();
        workspace.selected_folders = BTreeSet::from(["Archive/Docs/".to_owned()]);
        workspace.delete_selection(&context);
        finish_job(&mut workspace);
        assert!(staged(&workspace).is_empty());
        assert_eq!(workspace.document.as_ref().unwrap().edits.removed.len(), 2);
        // One Undo restores the entries and the new folder together.
        workspace.dispatch_command(WorkspaceCommand::Undo, &context);
        finish_job(&mut workspace);
        assert_eq!(staged(&workspace), [format!("Archive/Docs/{first}/")]);
        assert!(
            workspace
                .document
                .as_ref()
                .unwrap()
                .edits
                .removed
                .is_empty()
        );
    }

    #[test]
    fn the_inspector_says_a_new_folder_is_not_saved_yet() {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = moving_workspace(&fixture, &context);
        let size = egui::vec2(1400.0, 1100.0);
        let inferred =
            "This folder is inferred from entry paths. Extraction includes its descendants.";
        workspace.selected_folder = Some("Docs/".into());
        native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
        let output = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
        assert!(painted_text_rect(&output, inferred).is_some());
        assert!(painted_text_rect(&output, super::super::new_folder::NEW_FOLDER_NOTE).is_none());

        workspace.selected_folders = BTreeSet::from(["Docs/".to_owned()]);
        new_folder(&mut workspace, &context);
        workspace.inline_rename = None;
        let (first, _) = default_names();
        assert_eq!(
            workspace.selected_folder.as_deref(),
            Some(format!("Docs/{first}/").as_str())
        );
        native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
        let output = native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
        assert!(painted_text_rect(&output, super::super::new_folder::NEW_FOLDER_NOTE).is_some());
        assert!(painted_text_rect(&output, inferred).is_none());
    }

    #[test]
    fn new_folder_waits_while_the_source_has_changed() {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = moving_workspace(&fixture, &context);
        workspace.source_changed = true;
        assert!(!workspace.toolbar_state().can_new_folder);
        workspace.dispatch_command(WorkspaceCommand::NewFolder, &context);
        assert!(workspace.current.is_none());
        assert!(!workspace.has_staged_edits());
    }

    #[test]
    fn a_search_that_hides_the_new_folder_is_cleared_to_name_it() {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = moving_workspace(&fixture, &context);
        let (first, _) = default_names();
        workspace.dispatch_command(WorkspaceCommand::SearchQuery("readme".into()), &context);
        finish_job(&mut workspace);
        workspace.dispatch_command(WorkspaceCommand::NewFolder, &context);
        finish_job(&mut workspace);
        let folder = workspace.created_folder.take().expect("a created folder");
        workspace.name_created_folder(&folder, &context);
        // The search is cleared and the rows are rebuilt before naming.
        assert!(workspace.query.is_empty());
        assert!(workspace.inline_rename.is_none());
        finish_job(&mut workspace);
        let folder = workspace.created_folder.take().expect("naming retried");
        workspace.name_created_folder(&folder, &context);
        let editor = workspace.inline_rename.as_ref().expect("name editor");
        assert_eq!(editor.key, RowKey::Folder(format!("{first}/")));
    }

    #[test]
    fn undo_keeps_only_the_folders_a_step_changed() {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = moving_workspace(&fixture, &context);
        let (first, second) = default_names();
        new_folder(&mut workspace, &context);
        workspace.inline_rename = None;
        workspace.selected_folders.clear();
        new_folder(&mut workspace, &context);
        workspace.inline_rename = None;
        // Undo removes only the second folder, Redo adds it back.
        workspace.dispatch_command(WorkspaceCommand::Undo, &context);
        finish_job(&mut workspace);
        assert_eq!(staged(&workspace), [format!("{first}/")]);
        workspace.dispatch_command(WorkspaceCommand::Redo, &context);
        finish_job(&mut workspace);
        assert_eq!(
            staged(&workspace).into_iter().collect::<BTreeSet<_>>(),
            BTreeSet::from([format!("{first}/"), format!("{second}/")])
        );
    }
}

/// Files lists the place it selects at start, unless the macOS rule keeps
/// a protected place closed until the user opens it (#671).
#[test]
fn files_lists_its_start_place_unless_macos_protects_it() {
    for macos in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let downloads = home.path().join("Downloads");
        fs::create_dir(&downloads).unwrap();
        let place = filesystem::Place {
            path: downloads.clone(),
            label: "Downloads".into(),
            custom: false,
            status: filesystem::PlaceStatus::Available,
        };
        let browser = FilesystemBrowser::with_places(egui::Context::default(), vec![place]);
        let mut workspace = ArchiveWorkspace {
            filesystem: Some(browser.unwrap()),
            filesystem_initialized: true,
            ..Default::default()
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !workspace.filesystem_startup_expanded {
            assert!(std::time::Instant::now() < deadline, "Files did not start");
            workspace.poll_filesystem_favorites_with(|places| {
                filesystem::startup_place_for(places, Some(home.path()), macos)
            });
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let browser = workspace.filesystem.as_ref().unwrap();
        let listed = browser.pending(&downloads) || browser.listing(&downloads).is_some();
        assert_eq!(workspace.selected_place.as_ref(), Some(&downloads));
        assert_eq!(
            workspace.expanded_places.contains(&downloads),
            !macos,
            "macOS: {macos}"
        );
        assert_eq!(listed, !macos, "macOS: {macos}");
    }
}

mod activity;
mod add_inputs;
mod appearance;
mod apple_double;
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
mod archive_folders;
mod archive_passwords;
mod change_warning;
mod collect;
mod commands;
mod commands_after_click;
mod context_menus;
mod copying;
mod damaged_images;
mod direct_mode;
mod disk_drop;
#[cfg(all(
    feature = "native-capture",
    any(target_os = "macos", windows, target_os = "linux")
))]
mod drag_memory;
mod drag_targets;
mod drawn_forms;
mod drop_bar;
mod editions;
mod extraction_sheet;
mod file_access;
mod file_transfer;
mod filters;
mod forms;
mod help;
mod hit_test;
mod inline_rename;
mod keyboard;
mod keys_after_click;
mod large_open;
mod layout;
#[cfg(target_os = "macos")]
mod macos_preview;
mod message_export;
mod native_paths;
mod nested_archives;
mod open_choice;
mod open_failure;
mod open_with;
mod operations;
mod palette;
mod passwords;
mod popup_buttons;
mod post_actions;
mod preset_use;
mod presets;
#[cfg(feature = "native-capture")]
mod rar_capture;
mod recovery;
mod relocation;
#[cfg(target_os = "macos")]
mod sharing;
mod staged_changes;
mod support;
mod system_clipboard;
mod system_open;
mod temporary_copies;
mod testing;
mod thumbnails;
mod unpacker;
mod user_started_work;
mod views;
mod workspace_response;

/// A parent without native handles, as in a headless test.
pub(crate) struct NoNativeParent;

impl HasWindowHandle for NoNativeParent {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        Err(raw_window_handle::HandleError::NotSupported)
    }
}

impl HasDisplayHandle for NoNativeParent {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Err(raw_window_handle::HandleError::NotSupported)
    }
}

/// A workspace with a staged rename whose alerts go to a presenter that
/// records each request and gives `answer`.
fn workspace_with_native_alerts(
    fixture: &Fixture,
    context: &egui::Context,
    answer: NativeAlertAnswer,
) -> (
    ArchiveWorkspace,
    std::sync::Arc<std::sync::Mutex<Vec<NativeAlert>>>,
) {
    let mut workspace = moving_workspace(fixture, context);
    workspace.edit(
        super::edits::EditAction::Rename {
            key: RowKey::Entry(0),
            name: "memo.txt".into(),
        },
        context,
    );
    finish_job(&mut workspace);
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorder = asked.clone();
    workspace.set_native_alerts(Box::new(move |alert, parent| {
        assert!(
            parent.window.is_none(),
            "a headless test has no window handle"
        );
        recorder.lock().unwrap().push(alert);
        Box::pin(std::future::ready(answer.clone()))
    }));
    (workspace, asked)
}

#[test]
fn a_native_write_limits_choice_persists_and_cancel_keeps_the_saved_profile() {
    use super::new_archive::platform_case;
    use arcforge_core::settings::{Settings, ZipWriteProfile};

    // Windows writes the title and buttons in sentence case (#502).
    let cased = |labels: &[&str]| {
        labels
            .iter()
            .map(|label| platform_case(label))
            .collect::<Vec<_>>()
    };

    let fixture = Fixture::new(b"unused.txt");
    let path = fixture.directory.join("settings.json");
    let context = egui::Context::default();
    // Without a saved profile the desktop starts with No Limits; Use
    // Standard saves the user's explicit choice.
    let (mut workspace, asked) =
        workspace_with_native_alerts(&fixture, &context, NativeAlertAnswer::Action(0));
    workspace.load_settings(path.clone(), &context);
    assert_eq!(workspace.zip_write_profile, ZipWriteProfile::NoLimits);
    workspace.dispatch_command(WorkspaceCommand::ZipWriteLimits, &context);
    assert!(!workspace.toolbar_state().can_save);
    assert!(workspace.hold_window_close());
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    assert!(workspace.current.is_none());
    workspace.service_write_limits(&NoNativeParent, &context);
    assert!(workspace.has_staged_edits());
    assert!(workspace.toolbar_state().can_save);
    assert_eq!(workspace.zip_write_profile, ZipWriteProfile::Standard);
    let alerts = asked.lock().unwrap();
    let detail = &alerts[0].detail;
    assert!(detail.contains("Active · No Limits · no entry, size, read or time limit."));
    assert!(detail.contains(
        "Standard · 1 GiB per entry, 4 GiB total, 8 GiB read, 5 minutes, up to 100,000 entries."
    ));
    assert!(detail.contains(
        "Large Archives · 16 GiB per entry, 64 GiB total, 160 GiB read, 30 minutes, any number of entries."
    ));
    let labels: Vec<_> = alerts[0]
        .actions
        .iter()
        .map(|action| &*action.label)
        .collect();
    assert_eq!(labels, cased(&["Use Standard", "Use Large Archives"]));
    drop(alerts);
    drop(workspace);
    assert_eq!(
        Settings::load(&path).unwrap().zip_write_profile(),
        ZipWriteProfile::Standard
    );

    // The saved Standard stays after a restart; the second action chooses
    // Large Archives.
    let (mut workspace, asked) =
        workspace_with_native_alerts(&fixture, &context, NativeAlertAnswer::Action(1));
    workspace.load_settings(path.clone(), &context);
    assert_eq!(workspace.zip_write_profile, ZipWriteProfile::Standard);
    workspace.dispatch_command(WorkspaceCommand::ZipWriteLimits, &context);
    workspace.service_write_limits(&NoNativeParent, &context);
    assert_eq!(workspace.zip_write_profile, ZipWriteProfile::LargeArchives);
    let alerts = asked.lock().unwrap();
    assert!(alerts[0].detail.contains("Active · Standard"));
    let labels: Vec<_> = alerts[0]
        .actions
        .iter()
        .map(|action| &*action.label)
        .collect();
    assert_eq!(labels, cased(&["Remove Limits", "Use Large Archives"]));
    drop(alerts);
    drop(workspace);
    assert_eq!(
        Settings::load(&path).unwrap().zip_write_profile(),
        ZipWriteProfile::LargeArchives
    );

    let (mut workspace, asked) =
        workspace_with_native_alerts(&fixture, &context, NativeAlertAnswer::Cancel);
    workspace.load_settings(path.clone(), &context);
    workspace.dispatch_command(WorkspaceCommand::ZipWriteLimits, &context);
    workspace.service_write_limits(&NoNativeParent, &context);
    assert!(workspace.has_staged_edits());
    assert_eq!(workspace.zip_write_profile, ZipWriteProfile::LargeArchives);
    assert!(
        asked.lock().unwrap()[0]
            .detail
            .contains("Active · Large Archives")
    );
    drop(workspace);
    assert_eq!(
        Settings::load(&path).unwrap().zip_write_profile(),
        ZipWriteProfile::LargeArchives
    );

    // Remove Limits goes back to No Limits.
    let (mut workspace, asked) =
        workspace_with_native_alerts(&fixture, &context, NativeAlertAnswer::Action(0));
    workspace.load_settings(path.clone(), &context);
    workspace.dispatch_command(WorkspaceCommand::ZipWriteLimits, &context);
    workspace.service_write_limits(&NoNativeParent, &context);
    assert_eq!(workspace.zip_write_profile, ZipWriteProfile::NoLimits);
    let labels: Vec<_> = asked.lock().unwrap()[0]
        .actions
        .iter()
        .map(|action| action.label.to_string())
        .collect();
    assert_eq!(labels, cased(&["Remove Limits", "Use Standard"]));
    assert_eq!(workspace.status, "ZIP write limits · No Limits");
    drop(workspace);
    assert_eq!(
        Settings::load(&path).unwrap().zip_write_profile(),
        ZipWriteProfile::NoLimits
    );
}

/// Archive > macOS Metadata in Archives… (#494) asks with a native alert that has
/// a button for each choice this system offers besides Cancel: four on
/// macOS, three on Windows and Linux, which cannot apply the metadata. The
/// current choice is stated and is the default button, and a choice is
/// saved like the ZIP write limits.
#[test]
fn the_mac_metadata_choice_is_asked_natively_and_persists() {
    use super::new_archive::platform_case;
    use super::preferences::{mac_metadata_command, mac_metadata_policy_name as name};
    use arcforge_core::settings::Settings;

    let fixture = Fixture::new(b"unused.txt");
    let path = fixture.directory.join("settings.json");
    let context = egui::Context::default();
    let available = AppleDoublePolicy::AVAILABLE;
    let default = AppleDoublePolicy::default();
    let names = |alert: &NativeAlert| -> Vec<String> {
        alert
            .actions
            .iter()
            .map(|action| action.label.to_string())
            .collect()
    };

    // The second button chooses the first other choice.
    let (mut workspace, asked) =
        workspace_with_native_alerts(&fixture, &context, NativeAlertAnswer::Action(1));
    workspace.load_settings(path.clone(), &context);
    assert_eq!(workspace.apple_double_policy, default);
    assert!(workspace.toolbar_state().can_choose_mac_metadata);
    workspace.dispatch_command(WorkspaceCommand::MacMetadata, &context);
    assert!(workspace.hold_window_close());
    assert!(!workspace.toolbar_state().can_choose_mac_metadata);
    workspace.service_mac_metadata(&NoNativeParent, &context);
    let chosen = *available.iter().find(|choice| **choice != default).unwrap();
    assert_eq!(workspace.apple_double_policy, chosen);
    assert_eq!(
        workspace.status,
        format!("macOS metadata in archives · {}", name(chosen))
    );
    let alerts = asked.lock().unwrap();
    let alert = &alerts[0];
    assert_eq!(alert.question, platform_case("macOS Metadata in Archives"));
    assert_eq!(alert.actions.len(), available.len());
    assert_eq!(
        alert.actions.len(),
        if cfg!(target_os = "macos") { 4 } else { 3 }
    );
    assert_eq!(alert.dismiss, Dismiss::Cancel);
    assert!(!alert.loses_data);
    assert_eq!(alert.default_label(), name(default));
    let mut expected: Vec<String> = vec![name(default)];
    expected.extend(
        available
            .iter()
            .filter(|choice| **choice != default)
            .map(|choice| name(*choice)),
    );
    assert_eq!(names(alert), expected);
    assert!(
        alert
            .detail
            .contains(&format!("Active · {} · ", name(default))),
        "{}",
        alert.detail
    );
    // Apply to Files exists only where the metadata can be stored.
    assert_eq!(
        names(alert).contains(&platform_case("Apply to Files")),
        cfg!(target_os = "macos")
    );
    drop(alerts);
    drop(workspace);
    assert_eq!(Settings::load(&path).unwrap().apple_double(), chosen);

    // After a restart the saved choice is current, stated first and the
    // default button; Cancel keeps it.
    let (mut workspace, asked) =
        workspace_with_native_alerts(&fixture, &context, NativeAlertAnswer::Cancel);
    workspace.load_settings(path.clone(), &context);
    assert_eq!(workspace.apple_double_policy, chosen);
    workspace.dispatch_command(WorkspaceCommand::MacMetadata, &context);
    workspace.service_mac_metadata(&NoNativeParent, &context);
    assert!(workspace.mac_metadata_dialog.is_none());
    assert_eq!(workspace.apple_double_policy, chosen);
    let alert = asked.lock().unwrap()[0].clone();
    assert_eq!(alert.default_label(), name(chosen));
    assert!(alert.detail.contains(&format!("Active · {}", name(chosen))));
    drop(workspace);
    assert_eq!(Settings::load(&path).unwrap().apple_double(), chosen);

    // The command is in the Archive menu, cased as the platform writes it.
    let item = ArchiveWorkspace::default()
        .desktop_menus()
        .into_iter()
        .find_map(|menu| match menu {
            MenuEntry::Submenu { title, entries, .. } if title == "Archive" => {
                entries.into_iter().find_map(|entry| match entry {
                    MenuEntry::Item {
                        title,
                        command: MenuCommand::Workspace(WorkspaceCommand::MacMetadata),
                        ..
                    } => Some(title),
                    _ => None,
                })
            }
            _ => None,
        })
        .expect("Archive menu item");
    assert_eq!(item, mac_metadata_command());
    assert_eq!(item, platform_case("macOS Metadata in Archives…"));
}

#[test]
fn custom_favorites_add_rename_reorder_remove_and_restore_without_parsing_labels() {
    use arcforge_core::settings::Settings;

    let fixture = Fixture::new(b"unused.txt");
    let settings_path = fixture.directory.join("settings.json");
    let context = egui::Context::default();
    let base = std::env::current_dir().unwrap();
    let first = base.join("favorite-fixture-one");
    let second = base.join("favorite-fixture-two");
    let mut workspace = ArchiveWorkspace {
        filesystem: Some(FilesystemBrowser::without_platform_places(context.clone()).unwrap()),
        ..Default::default()
    };
    workspace.load_settings(settings_path.clone(), &context);
    workspace.add_favorite(first.clone(), &context);
    workspace.add_favorite(second.clone(), &context);
    let selected = workspace.files_selected_index().unwrap();
    assert_eq!(workspace.favorites_rows[selected].path, second);
    workspace.begin_favorite_label_edit();
    workspace.favorite_label_edit.as_mut().unwrap().1 = "Renamed / display only".into();
    workspace.apply_favorite_label(&context);
    workspace.move_selected_favorite(-1, &context);
    assert_eq!(workspace.favorite_places[0].path, second);
    assert_eq!(workspace.favorite_places[0].label, "Renamed / display only");
    workspace.select_files_folder(first.clone());
    workspace.remove_selected_favorite(&context);
    assert_eq!(workspace.files_selected_index(), None);
    drop(workspace);

    assert_eq!(
        Settings::load(&settings_path).unwrap().favorite_places(),
        [FavoritePlace {
            path: second,
            label: "Renamed / display only".into(),
        }]
    );
}

#[test]
fn temporary_locations_are_not_saved_as_favorites() {
    let fixture = Fixture::new(b"unused.txt");
    let settings_path = fixture.directory.join("settings.json");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings_path.clone(), &context);
    workspace.add_favorite(fixture.directory.clone(), &context);
    assert!(workspace.favorite_places.is_empty());
    assert!(
        workspace
            .filesystem_error
            .as_deref()
            .is_some_and(|error| error.contains("Temporary"))
    );
    drop(workspace);
    assert!(
        Settings::load(&settings_path)
            .unwrap()
            .favorite_places()
            .is_empty()
    );
}

#[test]
fn pane_width_preferences_restore_and_save_at_window_close() {
    let fixture = Fixture::new(b"unused.txt");
    let settings_path = fixture.directory.join("settings.json");
    let context = egui::Context::default();
    let mut settings = Settings::default();
    settings.set_pane_sizes(PaneSizes {
        favorites: 230.0,
        inspector: 410.0,
    });
    settings.save(&settings_path).unwrap();

    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings_path.clone(), &context);
    assert_eq!(workspace.sidebar_width, 230.0);
    assert_eq!(workspace.inspector_width, 410.0);
    workspace.sidebar_width = 250.0;
    workspace.inspector_width = 430.0;
    workspace.save_layout(&context);
    drop(workspace);
    assert_eq!(
        Settings::load(&settings_path).unwrap().pane_sizes(),
        Some(PaneSizes {
            favorites: 250.0,
            inspector: 430.0,
        })
    );
}

#[cfg(target_os = "macos")]
fn settle_settings_reset(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while workspace.reset_settings_dialog.is_some() {
        assert!(std::time::Instant::now() < deadline, "{}", workspace.status);
        workspace.poll_settings(context);
        workspace.service_reset_settings(&NoNativeParent, context);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_settings_reset_cancel_is_default_and_confirmation_waits_for_the_saved_preferences() {
    let fixture = Fixture::new(b"untouched.txt");
    let path = fixture.directory.join("settings.json");
    let context = egui::Context::default();
    let mut settings = Settings::default();
    settings.set_appearance(Appearance::Dark);
    settings.set_use_system_viewer_for_previews(false);
    settings.set_pane_sizes(PaneSizes {
        favorites: 267.0,
        inspector: 320.0,
    });
    settings.save(&path).unwrap();
    let original = fs::read(&path).unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(path.clone(), &context);
    let mut other = ArchiveWorkspace::default();
    other.load_settings(path.clone(), &context);
    workspace.set_native_alerts(Box::new(|alert, _| {
        assert_eq!(alert.dismiss, lifecycle::Dismiss::Cancel);
        assert_eq!(alert.destructive, Some(0));
        assert!(alert.detail.contains("remembered passwords will stay"));
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    workspace.reset_settings_dialog = Some(preferences::ResetSettingsDialog::default());
    workspace.service_reset_settings(&NoNativeParent, &context);
    assert!(workspace.reset_settings_dialog.is_none());
    assert_eq!(workspace.appearance, Appearance::Dark);
    assert!(!workspace.use_system_viewer_for_previews());
    assert_eq!(fs::read(&path).unwrap(), original);

    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    workspace.reset_settings_dialog = Some(preferences::ResetSettingsDialog::default());
    workspace.service_reset_settings(&NoNativeParent, &context);
    assert_eq!(workspace.appearance, Appearance::Dark);
    workspace.save_layout(&context);
    settle_settings_reset(&mut workspace, &context);
    assert_eq!(workspace.appearance, Appearance::System);
    assert!(workspace.use_system_viewer_for_previews());
    assert_eq!(workspace.sidebar_width, 0.0);
    drop(workspace);
    // An unchanged window that gained focus cannot restore the old widths on quit.
    other.refresh_shared_settings(&context);
    other.save_layout(&context);
    drop(other);
    let saved = Settings::load(&path).unwrap();
    assert!(saved.use_system_viewer_for_previews());
    assert_eq!(saved.appearance(), Appearance::System);
    assert_eq!(saved.pane_sizes(), None);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_settings_reset_acknowledgment_keeps_another_windows_later_preview_choice() {
    let fixture = Fixture::new(b"untouched.txt");
    let path = fixture.directory.join("settings.json");
    let context = egui::Context::default();
    let mut settings = Settings::default();
    settings.set_appearance(Appearance::Dark);
    settings.save(&path).unwrap();
    let mut first = ArchiveWorkspace::default();
    let mut other = ArchiveWorkspace::default();
    first.load_settings(path.clone(), &context);
    other.load_settings(path.clone(), &context);
    other.share_preview_viewer_with(&first);
    first.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    first.reset_settings_dialog = Some(preferences::ResetSettingsDialog::default());
    first.service_reset_settings(&NoNativeParent, &context);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while Settings::load(&path).unwrap().appearance() != Appearance::System {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    other.save_setting(
        preferences::Change::UseSystemViewerForPreviews(false),
        &context,
    );
    other.settings_saver = None;
    settle_settings_reset(&mut first, &context);
    assert!(!first.use_system_viewer_for_previews());
    assert!(!other.use_system_viewer_for_previews());
    assert!(
        !Settings::load(&path)
            .unwrap()
            .use_system_viewer_for_previews()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_failed_settings_reset_keeps_the_live_choices_and_the_replacement() {
    // The compact third document loads, but the indented output would exceed 1 MiB.
    let large = format!(r#"{{"extension":[{}1]}}"#, "1,".repeat(160_000));
    for changed in [
        r#"{"appearance":"#,
        r#"{"schema_version":999,"extension":42}"#,
        large.as_str(),
    ] {
        let fixture = Fixture::new(b"untouched.txt");
        let path = fixture.directory.join("settings.json");
        let original = fs::read(&fixture.path).unwrap();
        let context = egui::Context::default();
        let mut settings = Settings::default();
        settings.set_appearance(Appearance::Dark);
        settings.set_use_system_viewer_for_previews(false);
        settings.set_show_hidden_files(true);
        settings.set_pane_sizes(PaneSizes {
            favorites: 267.0,
            inspector: 320.0,
        });
        settings.save(&path).unwrap();
        let mut workspace = ArchiveWorkspace::default();
        workspace.load_settings(path.clone(), &context);
        let loaded = workspace.stored.clone();
        fs::write(&path, changed).unwrap();
        if changed == large {
            assert!(Settings::load(&path).is_ok());
        }
        workspace.set_native_alerts(Box::new(|_, _| {
            Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
        }));
        workspace.reset_settings_dialog = Some(preferences::ResetSettingsDialog::default());
        workspace.service_reset_settings(&NoNativeParent, &context);
        assert_eq!(
            workspace.appearance,
            Appearance::Dark,
            "before the worker replies"
        );
        settle_settings_reset(&mut workspace, &context);
        assert_eq!(workspace.appearance, Appearance::Dark);
        assert_eq!(workspace.stored, loaded);
        assert_eq!(workspace.sidebar_width, 267.0);
        assert!(workspace.show_hidden_files);
        assert!(!workspace.use_system_viewer_for_previews());
        assert!(
            workspace
                .error
                .as_deref()
                .is_some_and(|s| s.contains("reset")),
            "{:?}",
            workspace.error
        );
        assert!(!workspace.status.contains("were reset"));
        drop(workspace);
        assert_eq!(fs::read_to_string(path).unwrap(), changed);
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_unreadable_settings_reset_does_not_resume_writing_a_restored_profile() {
    let fixture = Fixture::new(b"untouched.txt");
    let path = fixture.directory.join("settings.json");
    fs::write(&path, b"{").unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(path.clone(), &context);
    let restored = r#"{"appearance":"dark","extension":"rescued"}"#;
    fs::write(&path, restored).unwrap();
    workspace.set_appearance(Appearance::Light, &context);
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    workspace.reset_settings_dialog = Some(preferences::ResetSettingsDialog::default());
    workspace.service_reset_settings(&NoNativeParent, &context);
    settle_settings_reset(&mut workspace, &context);
    assert!(workspace.settings_recovery.is_some());
    assert_eq!(workspace.appearance, Appearance::Light);
    workspace.save_layout(&context);
    drop(workspace);
    assert_eq!(fs::read_to_string(path).unwrap(), restored);
}

#[test]
fn reset_confirmation_restores_defaults_and_keeps_unowned_settings() {
    let fixture = Fixture::new(b"unused.txt");
    let settings_path = fixture.directory.join("settings.json");
    fs::write(
        &settings_path,
        br#"{"appearance":"dark","favorites_visible":false,"extension":{"keep":true}}"#,
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings_path.clone(), &context);
    assert_eq!(workspace.appearance, Appearance::Dark);
    assert!(!workspace.show_sidebar);
    workspace.set_native_alerts(Box::new(|alert, parent| {
        assert_eq!(alert.question, "Reset ArcForge settings?");
        assert!(parent.window.is_none());
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    workspace.reset_settings_dialog = Some(preferences::ResetSettingsDialog::default());
    workspace.service_reset_settings(&NoNativeParent, &context);
    #[cfg(target_os = "macos")]
    settle_settings_reset(&mut workspace, &context);
    assert_eq!(workspace.appearance, Appearance::System);
    assert!(workspace.show_sidebar);
    assert!(workspace.show_inspector);
    drop(workspace);

    let restored = Settings::load(&settings_path).unwrap();
    assert_eq!(restored.appearance(), Appearance::System);
    assert!(restored.favorites_visible());
    let json = fs::read_to_string(&settings_path).unwrap();
    assert!(json.contains("\"extension\""));
    assert!(!json.contains("\"appearance\""));
    assert!(!json.contains("\"favorites_visible\""));
}

#[cfg(feature = "native-capture")]
#[test]
fn the_capture_observer_sees_the_owned_zip_write_limits_alert() {
    use super::new_archive::platform_case;

    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_alerts(Box::new(|alert, parent| {
        assert_eq!(alert.question, platform_case("ZIP Write Limits"));
        assert!(parent.window.is_none(), "the test has no native parent");
        Box::pin(std::future::pending())
    }));

    workspace.dispatch_command(WorkspaceCommand::ZipWriteLimits, &context);
    workspace.service_write_limits(&NoNativeParent, &context);

    let alert = workspace
        .capture_pending_alert()
        .expect("the capture observer must see the presented system alert");
    assert_eq!(alert.question, platform_case("ZIP Write Limits"));
    assert!(alert.detail.contains("Active · No Limits"));
    assert_eq!(alert.actions[0].label, platform_case("Use Standard"));
    assert_eq!(alert.actions[1].label, platform_case("Use Large Archives"));
}

#[test]
fn a_native_alert_asks_the_save_question_and_dont_save_closes() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, asked) =
        workspace_with_native_alerts(&fixture, &context, NativeAlertAnswer::Action(1));
    workspace.close(&context);
    workspace.service_native_picker(&NoNativeParent, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    let alert = &asked[0];
    assert!(
        alert
            .question
            .starts_with("Do you want to save the changes"),
        "{}",
        alert.question
    );
    assert_eq!(
        alert.detail,
        "Your changes will be lost if you don't save them."
    );
    assert_eq!(
        alert
            .actions
            .iter()
            .map(|action| (action.label.as_ref(), action.access_key))
            .collect::<Vec<_>>(),
        [("Save", 'S'), ("Don't Save", 'n')]
    );
    assert!(!alert.loses_data, "a save prompt has no warning icon");
    assert!(
        workspace.document.is_none(),
        "Don't Save closed the archive"
    );
}

#[test]
fn a_cancelled_or_unavailable_native_alert_keeps_the_document() {
    for answer in [
        NativeAlertAnswer::Cancel,
        NativeAlertAnswer::Action(7),
        NativeAlertAnswer::Unavailable("TaskDialogIndirect failed".into()),
    ] {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let (mut workspace, _) = workspace_with_native_alerts(&fixture, &context, answer.clone());
        workspace.close(&context);
        workspace.service_native_picker(&NoNativeParent, &context);
        assert!(workspace.document.is_some(), "{answer:?}");
        assert!(workspace.toolbar_state().dirty, "{answer:?}");
        assert!(workspace.transition.is_none(), "{answer:?}");
        assert_eq!(
            workspace
                .error
                .as_deref()
                .is_some_and(|error| error.contains("could not ask")),
            matches!(answer, NativeAlertAnswer::Unavailable(_)),
            "{answer:?}: {:?}",
            workspace.error
        );
    }
}

/// Without a presenter and a window, macOS cannot ask in an alert that
/// belongs to ArcForge, so the close prompt is unavailable at once: the
/// edits stay and the user is told. Elsewhere the test build's stand-in
/// for rfd is an alert that nobody answers.
#[test]
fn without_a_presenter_or_window_the_macos_close_prompt_is_unavailable() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    workspace.close(&context);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.document.is_some());
    assert!(workspace.toolbar_state().dirty);
    if cfg!(target_os = "macos") {
        assert!(workspace.transition.is_none());
        assert!(
            workspace
                .error
                .as_deref()
                .is_some_and(|error| error.contains("could not ask")),
            "{:?}",
            workspace.error
        );
    } else {
        assert!(workspace.alert_pending());
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
    }
}

#[test]
fn discard_and_revert_alerts_warn_and_name_their_action() {
    let discard = Prompt::Discard {
        source_changed: false,
    }
    .native_alert("report.zip");
    assert!(discard.loses_data);
    assert_eq!(discard.actions.len(), 1);
    assert_eq!(discard.actions[0].label, "Discard Changes");
    let revert = Prompt::Revert {
        source_changed: true,
    };
    assert_eq!(revert.native_alert("report.zip").actions[0].label, "Revert");
    assert_eq!(
        revert.decide_native(&NativeAlertAnswer::Action(0)),
        Decision::Proceed
    );
    assert_eq!(
        revert.decide_native(&NativeAlertAnswer::Action(1)),
        Decision::Cancel
    );
    assert_eq!(
        Prompt::SaveChanges.decide_native(&NativeAlertAnswer::Action(0)),
        Decision::Save
    );
}

/// Wakes a waiting test thread when the alert thread answers.
struct ThreadWake(std::thread::Thread);

impl std::task::Wake for ThreadWake {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn wait_for_answer(mut future: NativeAlertFuture) -> NativeAlertAnswer {
    let waker = std::task::Waker::from(Arc::new(ThreadWake(std::thread::current())));
    let mut context = std::task::Context::from_waker(&waker);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let std::task::Poll::Ready(answer) = future.as_mut().poll(&mut context) {
            return answer;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the alert thread never answered"
        );
        std::thread::park_timeout(std::time::Duration::from_millis(100));
    }
}

#[test]
fn an_alert_thread_wakes_its_poller_with_the_answer() {
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let future = answer_on_thread(move || {
        let _ = wait.recv();
        NativeAlertAnswer::Action(1)
    });
    let mut future = future;
    let waker = std::task::Waker::from(Arc::new(ThreadWake(std::thread::current())));
    assert!(
        future
            .as_mut()
            .poll(&mut std::task::Context::from_waker(&waker))
            .is_pending()
    );
    release.send(()).unwrap();
    assert_eq!(wait_for_answer(future), NativeAlertAnswer::Action(1));
}

#[test]
fn an_answer_before_the_first_poll_and_a_failed_dialog_both_arrive() {
    let early = answer_on_thread(|| NativeAlertAnswer::Cancel);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(wait_for_answer(early), NativeAlertAnswer::Cancel);
    // Exercise the dialog thread's unwind cleanup without waiting for the
    // process-wide panic hook to print a backtrace.
    let failed = answer_on_thread(|| std::panic::resume_unwind(Box::new("the dialog failed")));
    assert!(matches!(
        wait_for_answer(failed),
        NativeAlertAnswer::Unavailable(_)
    ));
}

#[test]
fn files_sidebar_fades_only_overflowing_glyphs_in_place() {
    fn draw(width: f32) -> egui::epaint::TextShape {
        let context = egui::Context::default();
        configure_style(&context);
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 24.0), egui::Sense::hover());
            paint_sidebar_name(
                ui,
                rect,
                "A long synthetic filename.zip",
                typography::regular(METRICS.body),
                egui::Color32::WHITE,
            );
        });
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .find_map(|clipped| match clipped.shape {
                egui::Shape::Text(text) => Some(text),
                _ => None,
            })
            .expect("the sidebar painted its filename")
    }

    let full = draw(240.0);
    let narrow = draw(90.0);
    let full_row = &full.galley.rows[0].visuals;
    let narrow_row = &narrow.galley.rows[0].visuals;
    let full_vertices = &full_row.mesh.vertices[full_row.glyph_vertex_range.clone()];
    let narrow_vertices = &narrow_row.mesh.vertices[narrow_row.glyph_vertex_range.clone()];
    assert_eq!(full.pos, narrow.pos);
    assert_eq!(full_vertices.len(), narrow_vertices.len());
    assert!(full_vertices.iter().all(|vertex| vertex.color.a() == 255));
    assert!(
        narrow_vertices
            .iter()
            .any(|vertex| (1..255).contains(&vertex.color.a()))
    );
    for (full, narrow) in full_vertices.iter().zip(narrow_vertices) {
        assert_eq!(full.pos, narrow.pos);
        if narrow.pos.x <= 78.0 {
            assert_eq!(full.color, narrow.color);
        } else if narrow.pos.x >= 90.0 {
            assert_eq!(narrow.color.a(), 0);
        }
    }
}

#[test]
fn portable_inspector_heading_opens_the_preview_window() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().unwrap();
    let entry = document.entry(0).unwrap();
    let draw = |workspace: &mut ArchiveWorkspace, events| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 100.0),
            )),
            events,
            ..Default::default()
        };
        context
            .run_ui(input, |ui| {
                workspace.inspector_file_heading(ui, entry, true)
            })
            .textures_delta
            .clear();
    };
    let position = egui::pos2(300.0, 14.0);
    draw(&mut workspace, vec![egui::Event::PointerMoved(position)]);
    for pressed in [true, false] {
        draw(
            &mut workspace,
            vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
    assert_eq!(
        workspace.preview_window,
        Some((workspace.generation, entry.id))
    );
    assert!(workspace.native_preview_control().is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn quick_look_uses_the_rendered_png_and_respects_an_explicit_hex_selection() {
    let fixture = Fixture::new(b"unused.txt");
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(8, 8)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let original = stored_zip_entries(&[(b"Pixels.png", png.get_ref())]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);

    let document = workspace.document.as_ref().unwrap();
    assert!(quick_look::eligible(
        &document.properties,
        document.entry(0).unwrap(),
        document.snapshot.path()
    ));
    let mut entry = document.entry(0).unwrap().clone();
    let mut properties = document.properties.clone();
    properties.format = "zip64".into();
    assert!(quick_look::eligible(&properties, &entry, &fixture.path));
    let recovery = arcforge_core::archive::temporary::recovery_root().unwrap();
    assert!(!quick_look::eligible(
        &properties,
        &entry,
        &recovery.join("Copy.zip")
    ));
    entry.encrypted = true;
    assert!(!quick_look::eligible(&properties, &entry, &fixture.path));
    entry.encrypted = false;
    properties.header_encrypted = Some(true);
    assert!(!quick_look::eligible(&properties, &entry, &fixture.path));
    assert_eq!(
        workspace
            .quick_look_raster(0)
            .map(|raster| raster.resolution()),
        Some([8, 8])
    );
    assert!(workspace.quick_look_raster(1).is_none());
    workspace.preview_show_image = false;
    workspace.preview_hex = true;
    assert!(workspace.quick_look_raster(0).is_none());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[cfg(target_os = "macos")]
#[test]
fn embedded_quick_look_hides_for_hex_and_releases_when_the_selection_changes() {
    let fixture = Fixture::new(b"unused.txt");
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(8, 8)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"Pixels.png", png.get_ref()), (b"other.txt", b"Next")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    context.set_embed_viewports(false);

    let latest = std::rc::Rc::new(std::cell::Cell::new("none"));
    workspace.set_embedded_quick_look(|_, _| true, {
        let latest = latest.clone();
        move |request| {
            latest.set(match request {
                EmbeddedQuickLookRequest::Show { .. } => "show",
                EmbeddedQuickLookRequest::Hide => "hide",
                EmbeddedQuickLookRequest::Release => "release",
            });
            latest.get() == "show"
        }
    });
    macos_preview::prepare_image(&context, &mut workspace);
    let draw = |workspace: &mut ArchiveWorkspace| {
        context
            .run_ui(Default::default(), |ui| {
                workspace.preview_view(ui, PreviewDisplay::Window);
            })
            .textures_delta
            .clear();
    };
    draw(&mut workspace);
    assert_eq!(latest.get(), "show");
    workspace.preview_show_image = false;
    workspace.preview_hex = true;
    draw(&mut workspace);
    assert_eq!(latest.get(), "hide");
    assert_eq!(
        workspace.preview.as_ref().unwrap().preview.bytes.as_slice(),
        png.get_ref(),
    );

    workspace.preview_show_image = true;
    draw(&mut workspace);
    assert_eq!(latest.get(), "show");
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::NONE, &context);
    assert_eq!(
        latest.get(),
        "release",
        "the previous file must disappear before the new preview loads"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn embedded_quick_look_uses_the_verified_rich_text_and_preserves_its_source() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::time::Duration;

    let note = include_bytes!("../../../tests/fixtures/embedded-preview-note.rtf");
    let original = stored_zip_entries(&[
        (b"Note.RTF", note.as_slice()),
        (b"Plain.rtf", b"This is plain text"),
    ]);
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    context.set_embed_viewports(false);

    let showing = std::rc::Rc::new(std::cell::Cell::new(false));
    workspace.set_embedded_quick_look(|_, _| true, {
        let showing = showing.clone();
        move |request| {
            let visible = matches!(request, EmbeddedQuickLookRequest::Show { .. });
            showing.set(visible);
            visible
        }
    });
    let document = workspace.document.clone().unwrap();
    workspace.open_preview_window(&context);
    let entry = document.entry(0).unwrap();
    assert!(workspace.prepare_quick_look(&context, &document, entry));
    let quick_look::Phase::Preparing(preparation) = &workspace.quick_look_phase else {
        panic!("the verified RTF should prepare for the system viewer");
    };
    let file = preparation
        .result
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .expect("a private copy of the complete RTF");
    assert_eq!(file.path().extension().unwrap(), "rtf");
    assert_eq!(fs::read(file.path()).unwrap(), note.as_slice());
    assert_eq!(
        fs::metadata(file.path()).unwrap().permissions().mode() & 0o777,
        0o400
    );
    assert!(!file.browse_images());
    let private_path = file.path().to_owned();
    workspace.quick_look_phase = quick_look::Phase::Ready {
        file: Arc::new(file),
        focus: false,
        pdf: false,
    };
    let draw = |workspace: &mut ArchiveWorkspace| {
        context
            .run_ui(Default::default(), |ui| {
                workspace.preview_view(ui, PreviewDisplay::Window);
            })
            .textures_delta
            .clear();
    };
    draw(&mut workspace);
    assert!(showing.get(), "show the formatted note first");
    workspace.preview_show_image = false;
    workspace.preview_hex = true;
    draw(&mut workspace);
    assert!(!showing.get(), "Hex is ArcForge's original-byte view");
    assert_eq!(
        workspace.preview.as_ref().unwrap().preview.bytes.as_slice(),
        note
    );
    workspace.preview_show_image = true;
    draw(&mut workspace);
    assert!(showing.get(), "return to the same verified file");
    assert_eq!(fs::read(private_path).unwrap(), note.as_slice());

    workspace.preview_show_image = false;
    workspace.preview_hex = true;
    workspace.preview_requested(&context);
    assert!(workspace.preview_is_loading(0));
    assert!(
        workspace.preview.is_none(),
        "the preview surfaces show refresh progress"
    );
    finish_job(&mut workspace);
    draw(&mut workspace);
    assert!(
        !showing.get() && workspace.preview_hex && !workspace.preview_show_image,
        "refreshing the inspector preserves the detached Hex view"
    );
    workspace.close_preview_window();
    assert!(!showing.get());

    workspace.use_system_viewer.choose(false);
    workspace.open_preview_window(&context);
    assert!(!workspace.prepare_quick_look(&context, &document, entry));
    draw(&mut workspace);
    assert!(
        !showing.get(),
        "the built-in preference keeps the original-byte view"
    );
    workspace.close_preview_window();
    workspace.use_system_viewer.choose(true);

    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.open_preview_window(&context);
    assert!(!workspace.prepare_quick_look(&context, &document, document.entry(1).unwrap()));
    assert!(
        !showing.get(),
        "a filename cannot opt plain text into Quick Look"
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[cfg(target_os = "macos")]
#[test]
fn embedded_quick_look_uses_the_verified_pdf_and_keeps_hex_in_the_same_window() {
    use std::sync::{Condvar, Mutex};
    use std::time::{Duration, Instant};

    static VALIDATION: (Mutex<(bool, bool)>, Condvar) =
        (Mutex::new((false, false)), Condvar::new());
    fn hold_first_validation(_: &std::path::Path, _: usize) -> bool {
        let (state, changed) = &VALIDATION;
        let mut state = state.lock().unwrap();
        state.0 = true;
        changed.notify_all();
        let _ = changed.wait_timeout_while(state, Duration::from_secs(5), |state| !state.1);
        true
    }

    // The test observes the file passed to AppKit. AppKit rendering is tested separately.
    let bytes = b"%PDF-1.6\n%\xff\x00\xfe\n%%EOF\n";
    let fixture = Fixture::new(b"Report.pdf");
    fs::write(&fixture.path, stored_zip(b"Report.pdf", bytes)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    context.set_embed_viewports(false);

    let shown = std::rc::Rc::new(std::cell::RefCell::new(None));
    workspace.set_embedded_quick_look(hold_first_validation, {
        let shown = shown.clone();
        move |request| {
            let path = match request {
                EmbeddedQuickLookRequest::Show { file, .. } => Some(file.path().to_owned()),
                EmbeddedQuickLookRequest::Hide | EmbeddedQuickLookRequest::Release => None,
            };
            let visible = path.is_some();
            *shown.borrow_mut() = path;
            visible
        }
    });
    let document = workspace.document.clone().unwrap();
    let entry = document.entry(0).unwrap();
    workspace.open_preview_window(&context);
    let window = workspace.preview_window;
    assert!(
        workspace.prepare_quick_look(&context, &document, entry),
        "system PDF mode should prepare the original document"
    );
    let draw = |workspace: &mut ArchiveWorkspace| {
        context
            .run_ui(Default::default(), |ui| {
                workspace.preview_view(ui, PreviewDisplay::Window);
            })
            .textures_delta
            .clear();
    };
    let (state, changed) = &VALIDATION;
    let (validation, timeout) = changed
        .wait_timeout_while(state.lock().unwrap(), Duration::from_secs(5), |state| {
            !state.0
        })
        .unwrap();
    assert!(!timeout.timed_out(), "the PDF is being validated");
    drop(validation);

    workspace.preview_show_image = false;
    workspace.preview_hex = true;
    draw(&mut workspace);
    assert!(shown.borrow().is_none());
    workspace.preview_show_image = true;
    let waits_for_previous_worker = workspace.prepare_quick_look(&context, &document, entry);
    state.lock().unwrap().1 = true;
    changed.notify_all();
    assert!(
        waits_for_previous_worker,
        "returning to PDF must retry after the canceled worker"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while matches!(workspace.quick_look_phase, quick_look::Phase::Deciding)
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(5));
        assert!(workspace.prepare_quick_look(&context, &document, entry));
    }
    let quick_look::Phase::Preparing(preparation) = &workspace.quick_look_phase else {
        panic!("system PDF mode prepares a private file on the worker");
    };
    let file = preparation
        .result
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap()
        .expect("generated Quick Look PDF");
    let path = file.path().to_owned();
    assert_eq!(path.file_name().unwrap(), "Preview.pdf");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    workspace.quick_look_phase = quick_look::Phase::Ready {
        file: Arc::new(file),
        focus: false,
        pdf: false,
    };

    draw(&mut workspace);
    assert_eq!(*shown.borrow(), Some(path.clone()));
    workspace.preview_show_image = false;
    workspace.preview_hex = true;
    draw(&mut workspace);
    assert!(shown.borrow().is_none());
    assert_eq!(workspace.preview_window, window);
    assert_eq!(
        workspace.preview.as_ref().unwrap().preview.bytes.as_slice(),
        bytes
    );

    workspace.preview_show_image = true;
    draw(&mut workspace);
    assert_eq!(*shown.borrow(), Some(path));
    workspace.close_preview_window();
    assert!(shown.borrow().is_none());
}

#[test]
fn a_platform_raster_does_not_replace_the_verified_preview_bytes() {
    let fixture = Fixture::new(b"photo.png");
    let mut image = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut image, image::ImageFormat::Png)
        .unwrap();
    let original = image.into_inner();
    fs::write(&fixture.path, stored_zip(b"photo.png", &original)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_preview_image_decoder(|_, _, _| {
        Some(egui::ColorImage::filled([1, 1], egui::Color32::BLUE))
    });
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let preview = workspace.preview.as_ref().unwrap();
    assert!(preview.preview.crc32_verified);
    assert_eq!(preview.preview.bytes.as_slice(), original);
    assert_eq!(
        preview.image.as_ref().unwrap().pixels(),
        [egui::Color32::BLUE]
    );

    workspace.set_preview_image_decoder(|_, _, _| None);
    workspace.preview_requested(&context);
    finish_job(&mut workspace);
    let preview = workspace.preview.as_ref().unwrap();
    assert_eq!(preview.preview.bytes.as_slice(), original);
    assert_eq!(preview.image.as_ref().unwrap().resolution(), [2, 2]);
}

#[test]
fn preview_window_reuses_current_payload_and_closes_on_escape_or_deselection() {
    fn key(key: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }
    }

    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_inspector = false;
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let request = workspace.request;
    let size = egui::vec2(1280.0, 800.0);
    let space = key(egui::Key::Space, true, egui::Modifiers::NONE);
    let release = key(egui::Key::Space, false, egui::Modifiers::NONE);
    let shift_space = key(egui::Key::Space, true, egui::Modifiers::SHIFT);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        1,
        vec![shift_space, release.clone()],
    );
    assert!(workspace.preview_window.is_none());
    workspace.set_native_text_editing(true);
    native_workspace_frame(&context, &mut workspace, size, 2, vec![space.clone()]);
    assert!(workspace.preview_window.is_none());
    workspace.set_native_text_editing(false);
    // Egui recognizes a second key-down while Space is held as a repeat.
    native_workspace_frame(&context, &mut workspace, size, 3, vec![space.clone()]);
    assert!(workspace.preview_window.is_none());
    native_workspace_frame(&context, &mut workspace, size, 4, vec![release, space]);
    assert_eq!(workspace.preview_window, Some((workspace.generation, 0)));
    assert_eq!(workspace.request, request);
    assert!(!workspace.show_inspector);
    let escape = key(egui::Key::Escape, true, egui::Modifiers::NONE);
    native_workspace_frame(&context, &mut workspace, size, 5, vec![escape]);
    assert!(workspace.preview_window.is_none());
    assert_eq!(workspace.selected, Some(0));

    workspace.dispatch_command(WorkspaceCommand::OpenPreviewWindow, &context);
    assert!(workspace.preview_window.is_some());
    workspace.clear_selection();
    native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
    assert!(workspace.preview_window.is_none());
}

#[test]
fn arrow_keys_browse_the_visible_images_from_the_preview_window() {
    let fixture = Fixture::new(b"placeholder.txt");
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(2, 2)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"01.png", png.get_ref()),
            (b"02.txt", b"Keep ordinary files out of the image sequence."),
            (b"03.png", png.get_ref()),
            (b"Other/04.png", png.get_ref()),
            (b"05.png", png.get_ref()),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    let size = egui::vec2(1280.0, 800.0);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    assert!(workspace.preview.as_ref().unwrap().image.is_some());
    workspace.open_preview_window(&context);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    assert_eq!(
        workspace.preview_image_order.as_deref(),
        Some(&[0, 2, 4][..])
    );
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        2,
        vec![key(egui::Key::ArrowRight)],
    );
    finish_job(&mut workspace);
    assert_eq!(workspace.selected, Some(2));
    assert_eq!(
        workspace.preview_window_title().as_deref(),
        Some("03.png — Preview")
    );
    assert_eq!(workspace.preview.as_ref().unwrap().preview.entry_id, 2);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        3,
        vec![key(egui::Key::ArrowRight)],
    );
    finish_job(&mut workspace);
    assert_eq!(
        workspace.selected,
        Some(4),
        "the collapsed folder is outside the view"
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        4,
        vec![key(egui::Key::ArrowLeft)],
    );
    finish_job(&mut workspace);
    assert_eq!(workspace.selected, Some(2));
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        5,
        vec![key(egui::Key::ArrowLeft)],
    );
    finish_job(&mut workspace);
    assert_eq!(
        workspace.preview_window_title().as_deref(),
        Some("01.png — Preview")
    );
    let document = workspace.document.clone().unwrap();
    let visible = workspace
        .rows
        .iter()
        .copied()
        .filter(|row| !row_is(&document, *row, &RowKey::Entry(2)))
        .collect();
    workspace.replace_rows(visible, ViewMode::Outline);
    native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
    let mut shifted_right = key(egui::Key::ArrowRight);
    if let egui::Event::Key { modifiers, .. } = &mut shifted_right {
        *modifiers = egui::Modifiers::SHIFT;
    }
    native_workspace_frame(&context, &mut workspace, size, 7, vec![shifted_right]);
    assert_eq!(
        workspace.selected,
        Some(0),
        "text-selection arrows stay local"
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        8,
        vec![key(egui::Key::ArrowRight)],
    );
    finish_job(&mut workspace);
    assert_eq!(
        workspace.selected,
        Some(4),
        "the new projection drops the hidden next image"
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        9,
        vec![key(egui::Key::Escape)],
    );
    assert!(workspace.preview_window.is_none());
    assert_eq!(workspace.selected, Some(4));
}

#[test]
fn opening_a_mislabeled_image_full_screen_keeps_its_text_representation() {
    let fixture = Fixture::new(b"notes.png");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);

    workspace.dispatch_command(WorkspaceCommand::BrowseImagesFullScreen, &context);

    assert!(workspace.preview_fullscreen_requested);
    assert!(!workspace.preview_show_image);
    assert!(!workspace.preview_hex);
    assert_eq!(
        workspace.preview.as_ref().unwrap().preview.text(),
        Some("Fixture preview\n"),
    );
}

#[test]
fn files_horizontal_scroll_reaches_long_names_inside_deep_folders() {
    let context = egui::Context::default();
    configure_style(&context);
    let name = "Very long archive name inside a deeply nested folder, including its extension.zip";
    let size = egui::vec2(1280.0, 650.0);
    let location = |name: &str, depth| FavoritesRow {
        root_id: egui::Id::NULL,
        path: PathBuf::from(name),
        label: name.to_owned(),
        depth,
        kind: FavoritesRowKind::Archive,
        status: None,
    };
    let mut workspace = ArchiveWorkspace {
        show_sidebar: true,
        favorites_rows: vec![location("outer.zip", 0), location(name, 6)],
        ..Default::default()
    };
    workspace.set_native_toolbar_attached(cfg!(target_os = "macos"));
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let before = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let (nearby, _) = painted_text_rect(&before, "outer.zip").expect("sidebar row");
    let delta = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(-10_000.0, 0.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    };
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        3,
        vec![egui::Event::PointerMoved(nearby.center()), delta],
    );
    let after = native_workspace_frame(&context, &mut workspace, size, 4, vec![]);
    let (label, clip) = painted_text_rect(&after, name).expect("unshortened long archive name");
    assert!(
        label.right() <= clip.right(),
        "{label:?} is still clipped by {clip:?}"
    );
}

#[test]
fn pinned_folder_status_fits_the_visible_files_row_with_horizontal_overflow() {
    let checking = filesystem::PlaceStatus::Checking.detail().unwrap();
    let missing = filesystem::PlaceStatus::Missing.detail().unwrap();
    let folder = |label: &str, status: &str| FavoritesRow {
        root_id: egui::Id::NULL,
        path: PathBuf::from(label),
        label: label.to_owned(),
        depth: 0,
        kind: FavoritesRowKind::Directory {
            expanded: false,
            count: None,
        },
        status: Some(status.to_owned()),
    };
    let workspace_at = |width: f32| ArchiveWorkspace {
        show_sidebar: true,
        sidebar_width: width,
        favorites_rows: vec![
            folder("Atlas", checking),
            folder("Birch", missing),
            folder("Backup drive", missing),
            FavoritesRow {
                root_id: egui::Id::NULL,
                path: PathBuf::from("Long example archive.zip"),
                label: "Long example archive inside many nested folders.zip".into(),
                depth: 7,
                kind: FavoritesRowKind::Archive,
                status: None,
            },
        ],
        ..Default::default()
    };
    let frame = |width: f32| {
        // The pane keeps the width it was first shown with.
        let context = egui::Context::default();
        configure_style(&context);
        let mut workspace = workspace_at(width);
        workspace.set_native_toolbar_attached(cfg!(target_os = "macos"));
        let size = egui::vec2(1280.0, 650.0);
        native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
        let shown = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
        assert!(workspace.favorites_content_width > 170.0);
        shown
    };
    let narrow = frame(170.0);
    for (name, status) in [("Atlas", checking), ("Birch", missing)] {
        let (label, _) = painted_text_rect(&narrow, name).expect("pinned folder name");
        let (text, clip) = painted_text_rect(&narrow, status).expect("pinned folder status");
        assert!(
            text.width() > 0.0 && text.left() >= label.right() && text.right() <= clip.right(),
            "{status}: {text:?} overlaps {label:?} or extends past {clip:?}"
        );
    }
    // At every width the name is whole, and the status has what is left.
    for width in (170..=300).step_by(5) {
        let shown = frame(width as f32);
        let (name, clip) = painted_text_rect(&shown, "Backup drive").expect("pinned folder name");
        assert!(
            name.right() <= clip.right(),
            "{width}: {name:?} is cut by {clip:?}"
        );
    }
}

fn archive_key(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    [true, false]
        .map(|pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
        .to_vec()
}

#[cfg(target_os = "macos")]
#[test]
fn mac_archive_page_keys_leave_the_row_selection_unchanged() {
    use egui::{Key, Modifiers};
    let fixture = Fixture::new(b"guide.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"a.txt", b"a"), (b"b.txt", b"b"), (b"c.txt", b"c")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    for (frame, key, selected) in [
        (1, Key::ArrowDown, 0),
        (2, Key::ArrowDown, 1),
        (3, Key::End, 1),
        (4, Key::PageUp, 1),
        (5, Key::PageDown, 1),
        (6, Key::Home, 1),
        (7, Key::ArrowUp, 0),
    ] {
        native_workspace_frame(
            &context,
            &mut workspace,
            egui::vec2(1100.0, 620.0),
            frame,
            archive_key(key, Modifiers::NONE),
        );
        finish_job(&mut workspace);
        assert_eq!(workspace.selected, Some(selected), "{key:?}");
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn windows_page_keys_use_the_visible_archive_rows_and_respect_text_editing() {
    use egui::{Key, Modifiers};
    let fixture = Fixture::new(b"guide.txt");
    let names: Vec<_> = (0..100).map(|i| format!("Note {i:03}.txt")).collect();
    let entries: Vec<_> = names
        .iter()
        .map(|name| (name.as_bytes(), b"text".as_slice()))
        .collect();
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    let size = egui::vec2(1100.0, 620.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let press = |workspace: &mut ArchiveWorkspace, frame, key, modifiers| {
        native_workspace_frame_with(
            &context,
            workspace,
            size,
            frame,
            archive_key(key, modifiers),
            modifiers,
        );
        finish_job(workspace);
    };
    press(&mut workspace, 2, Key::End, Modifiers::NONE);
    assert_eq!(workspace.selected, Some(99));
    assert!(workspace.visible_rows.contains(&99));
    press(&mut workspace, 3, Key::PageUp, Modifiers::NONE);
    let above = workspace.selected.unwrap();
    assert!((70..98).contains(&above));
    press(&mut workspace, 4, Key::PageDown, Modifiers::SHIFT);
    assert_eq!(workspace.selected, Some(99));
    assert_eq!(workspace.selection_count(), 100 - above as usize);
    press(&mut workspace, 5, Key::Home, Modifiers::NONE);
    assert_eq!(workspace.selected, Some(0));
    assert_eq!(workspace.selection_count(), 1);
    assert!(workspace.visible_rows.contains(&0));
    workspace.set_native_text_editing(true);
    press(&mut workspace, 6, Key::End, Modifiers::NONE);
    assert_eq!(workspace.selected, Some(0));
}

#[test]
fn archive_arrows_move_between_rows_and_open_and_close_outline_folders() {
    let fixture = Fixture::new(b"guide.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Depth/alpha.txt", b"alpha"),
            (b"Depth/beta.txt", b"beta"),
            (b"Root.txt", b"root"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let size = egui::vec2(1280.0, 700.0);
    for (frame, key) in [
        (1, egui::Key::ArrowDown),
        (2, egui::Key::ArrowRight),
        (3, egui::Key::ArrowRight),
        (4, egui::Key::ArrowDown),
        (5, egui::Key::ArrowLeft),
        (6, egui::Key::ArrowLeft),
    ] {
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame,
            archive_key(key, egui::Modifiers::NONE),
        );
        finish_job(&mut workspace);
        match frame {
            1 | 2 | 5 | 6 => assert_eq!(workspace.selected_folder.as_deref(), Some("Depth/")),
            3 => assert_eq!(workspace.selected, Some(0)),
            4 => assert_eq!(workspace.selected, Some(1)),
            _ => unreachable!(),
        }
        if frame == 2 {
            assert!(workspace.expanded_folders.contains("Depth/"));
        }
    }
    assert!(workspace.expanded_folders.is_empty());
    assert_eq!(workspace.rows.len(), 2);
    workspace.set_native_text_editing(true);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        7,
        archive_key(egui::Key::ArrowDown, egui::Modifiers::NONE),
    );
    assert_eq!(workspace.selected_folder.as_deref(), Some("Depth/"));
}

#[test]
fn archive_views_preserve_path_list_and_browse_at_distinct_levels() {
    let fixture = Fixture::new(b"guide.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Docs/Letters/One.txt", b"one"),
            (b"Docs/Readme.txt", b"docs"),
            (b"Other/Readme.txt", b"other"),
            (b"Root.txt", b"root"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let size = egui::vec2(1280.0, 700.0);
    let document = workspace.document.clone().unwrap();
    workspace.dispatch_command(WorkspaceCommand::ViewFlatList, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.rows.len(), 4);
    assert_eq!(
        row_display_name(&document, workspace.rows[0], workspace.view_mode),
        "One.txt"
    );
    workspace.dispatch_command(WorkspaceCommand::ViewFlat, &context);
    finish_job(&mut workspace);
    assert_eq!(
        row_display_name(&document, workspace.rows[0], workspace.view_mode),
        "Docs/Letters/One.txt"
    );
    workspace.dispatch_command(WorkspaceCommand::ViewColumns, &context);
    finish_job(&mut workspace);
    let first = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let (docs, _) = painted_text_rect(&first, "Docs").expect("root folder in its column");
    click_workspace(
        &context,
        &mut workspace,
        size,
        docs.center(),
        egui::PointerButton::Primary,
        2,
    );
    finish_job(&mut workspace);
    assert_eq!(workspace.folder.as_deref(), Some("Docs/"));
    let columns = native_workspace_frame(&context, &mut workspace, size, 5, vec![]);
    let (parent, _) = painted_text_rect(&columns, "Other").expect("root column remains visible");
    let (child, _) =
        painted_text_rect(&columns, "Letters").expect("second column shows child folder");
    assert!(child.left() > parent.left() + 100.0, "{parent:?} {child:?}");
    assert!(painted_text_rect(&columns, "One.txt").is_none());
    workspace.dispatch_command(WorkspaceCommand::ViewIcons, &context);
    finish_job(&mut workspace);
    let icons = native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
    let (letters, _) = painted_text_rect(&icons, "Letters").expect("folder icon label");
    let (readme, _) = painted_text_rect(&icons, "Readme.txt").expect("file icon label");
    assert!((letters.center().y - readme.center().y).abs() < 1.0);
    assert!(painted_text_rect(&icons, "One.txt").is_none());
}

#[test]
fn compact_columns_keep_the_parent_lane_aligned_when_opening_a_child() {
    let fixture = Fixture::new(b"guide.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"Docs/Column.txt", b"child"), (b"Root.txt", b"root")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_sidebar = true;
    workspace.show_inspector = true;
    workspace.sidebar_width = 185.0;
    workspace.inspector_width = 300.0;
    workspace.dispatch_command(WorkspaceCommand::ViewColumns, &context);
    finish_job(&mut workspace);

    let size = egui::vec2(890.0, 620.0);
    let root = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let (folder, _) = painted_text_rect(&root, "Docs").expect("folder in the parent column");
    let (parent, _) = painted_text_rect(&root, "Root.txt").expect("file in the parent column");
    click_workspace(
        &context,
        &mut workspace,
        size,
        folder.center(),
        egui::PointerButton::Primary,
        2,
    );
    finish_job(&mut workspace);

    let columns = native_workspace_frame(&context, &mut workspace, size, 5, vec![]);
    let (after, _) = painted_text_rect(&columns, "Root.txt").expect("parent column stays visible");
    let (child, clip) =
        painted_text_rect(&columns, "Column.txt").expect("opened folder shows a second column");
    assert!(clip.contains_rect(child), "{child:?} outside {clip:?}");
    assert!(
        (after.left() - parent.left()).abs() <= 1.0,
        "opening the folder moved the parent column from {parent:?} to {after:?}"
    );
}

#[test]
fn preview_select_all_and_copy_use_the_payload_without_changing_archive_selection() {
    let fixture = Fixture::new(b"guide.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"guide.txt", b"one\ntwo\n"), (b"other.txt", b"other")]),
    )
    .unwrap();
    let context = egui::Context::default();
    context.set_embed_viewports(true);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_inspector = false;
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::OpenPreviewWindow, &context);
    let size = egui::vec2(1280.0, 700.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    for (frame, hex) in [(2, false), (3, true)] {
        workspace.preview_hex = hex;
        workspace.dispatch_command(WorkspaceCommand::SelectAll, &context);
        workspace.dispatch_command(WorkspaceCommand::Copy, &context);
        let output = native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
        #[cfg(target_os = "macos")]
        let output = {
            let mut output = output;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while workspace.preview_hex_copy.is_some() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "Hex formatting timed out"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
                output = native_workspace_frame(&context, &mut workspace, size, frame + 1, vec![]);
            }
            output
        };
        let expected = if hex {
            jobs::format_preview_hex(
                &workspace.preview.as_ref().unwrap().preview.bytes,
                &CancellationToken::new(),
            )
            .unwrap()
        } else {
            "one\ntwo\n".to_owned()
        };
        assert!(
            output
                .platform_output
                .commands
                .contains(&egui::OutputCommand::CopyText(expected))
        );
        assert_eq!(workspace.selected_entries, [0].into_iter().collect());
        assert_eq!(workspace.preview_window, Some((workspace.generation, 0)));
    }
}

#[test]
fn the_file_tab_shrinks_property_rows_before_the_preview_and_keeps_its_floor() {
    const RESERVE: f32 = 65.0;
    let fits = |split: FileTabSplit, available: f32, rows: usize| {
        split.preview + split.row * rows as f32 + RESERVE <= available + 0.01
    };
    // The 960 × 671 Windows window of #435: 433 points under the heading
    // for 11 rows. 28-point rows left the preview its 88-point floor, which
    // pushed the metadata header out of view; 22-point rows leave it 126.
    let old = split_file_tab(433.0, RESERVE, 11, 28.0, 88.0);
    assert_eq!(old.preview, 88.0);
    assert!(!fits(old, 433.0, 11));
    let windows = split_file_tab(433.0, RESERVE, 11, 22.0, 109.0);
    assert_eq!(
        windows,
        FileTabSplit {
            preview: 126.0,
            row: 22.0
        }
    );
    assert!(fits(windows, 433.0, 11));
    // With room, the preview takes half and the rows grow to their
    // regular height.
    let tall = split_file_tab(1000.0, RESERVE, 11, 22.0, 109.0);
    assert_eq!(
        tall,
        FileTabSplit {
            preview: 500.0,
            row: MACOS_PROPERTY_ROW_HEIGHT
        }
    );
    let between = split_file_tab(800.0, RESERVE, 11, 28.0, 109.0);
    assert_eq!(between.preview, 400.0);
    assert!((28.0..36.0).contains(&between.row));
    assert!(fits(between, 800.0, 11));
    // Without room the preview keeps its floor and the tab scrolls.
    let short = split_file_tab(200.0, RESERVE, 11, 22.0, 109.0);
    assert_eq!(
        short,
        FileTabSplit {
            preview: 109.0,
            row: 22.0
        }
    );
    let empty = split_file_tab(0.0, RESERVE, 0, 22.0, 109.0);
    assert_eq!(
        empty,
        FileTabSplit {
            preview: 109.0,
            row: 22.0
        }
    );
    for rows in 1..20 {
        for available in (0..1200).step_by(13).map(|points| points as f32) {
            for compact in [22.0, MACOS_COMPACT_PROPERTY_ROW_HEIGHT] {
                let split = split_file_tab(available, RESERVE, rows, compact, 109.0);
                assert!((compact..=MACOS_PROPERTY_ROW_HEIGHT).contains(&split.row));
                assert!(split.preview >= 109.0);
                // Above its floor the preview never takes more than half,
                // and the card and the closed header fit under it.
                if split.preview > 109.0 {
                    assert!(split.preview <= available * 0.5, "{available} {rows}");
                    assert!(fits(split, available, rows), "{available} {rows} {split:?}");
                }
            }
        }
    }
}

/// The File tab with the RAR capture's readings.csv selected, as the
/// platform draws it with tabs.
#[cfg(feature = "native-capture")]
fn rar_file_tab(context: &egui::Context, fixture: &Fixture) -> ArchiveWorkspace {
    configure_style(context);
    let path = fixture.directory.join("Field Notes.rar");
    let hex: String = include_str!("../../../tests/fixtures/rar-field-notes.hex")
        .split_whitespace()
        .collect();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    fs::write(&path, bytes).unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path, context);
    finish_job(&mut workspace);
    // macOS has the tabs with the inspector below the native toolbar;
    // Windows and Linux always have them.
    if cfg!(target_os = "macos") {
        workspace.set_native_toolbar_attached(true);
        workspace.set_native_inspector_in_titlebar(false);
    }
    for folder in ["Field Notes/", "Field Notes/Data/"] {
        workspace.expanded_folders.insert(folder.to_owned());
    }
    workspace.filter(context);
    finish_job(&mut workspace);
    select_entry(&mut workspace, "Field Notes/Data/readings.csv");
    workspace.preview_selected(context);
    finish_job(&mut workspace);
    assert!(workspace.uses_inspector_tabs());
    workspace
}

/// The File tab's layout after a few frames at `size`.
#[cfg(feature = "native-capture")]
fn file_tab_layout(
    context: &egui::Context,
    workspace: &mut ArchiveWorkspace,
    size: egui::Vec2,
) -> crate::native_capture::InspectorLayout {
    for frame in 0..3 {
        native_workspace_frame(context, workspace, size, frame, vec![]);
    }
    workspace.capture_file_tab.expect("the File tab's layout")
}

// The Windows gallery uses the extended title row and a 22 point
// compact property row. Other hosts use their own title and 28 point rows.
#[cfg(all(windows, feature = "native-capture"))]
#[test]
fn windows_rar_metadata_header_fits_under_the_csv_at_gallery_size() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = rar_file_tab(&context, &fixture);
    workspace.set_windows_title_bar(Some([48., 144., 30.]));
    let layout = file_tab_layout(&context, &mut workspace, egui::vec2(960., 640.));
    assert!(
        layout.preview_height >= layout.preview_floor && layout.disclosure_in_view,
        "{layout:?}"
    );
}

#[cfg(feature = "native-capture")]
#[test]
fn the_file_tab_keeps_the_metadata_header_in_view_whenever_the_preview_is_above_its_floor() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = rar_file_tab(&context, &fixture);
    let mut floored = false;
    for height in (480..=1000).rev().step_by(9) {
        let layout = file_tab_layout(&context, &mut workspace, egui::vec2(1280.0, height as f32));
        assert!(layout.property_rows >= 8, "{layout:?}");
        assert!(
            (COMPACT_PROPERTY_ROW_HEIGHT.round() as u32..=MACOS_PROPERTY_ROW_HEIGHT as u32)
                .contains(&layout.property_row_height),
            "{height}: {layout:?}"
        );
        assert!(layout.preview_height + 1 >= layout.preview_floor);
        if layout.preview_height > layout.preview_floor + 1 {
            assert!(layout.disclosure_in_view, "{height}: {layout:?}");
        } else {
            floored = true;
        }
    }
    assert!(
        floored,
        "the smallest window keeps the preview at its floor"
    );
}

/// #435: in the 960 × 671 Windows capture the File tab had 433 points under
/// the heading. The preview keeps at least 100 points, four lines of text,
/// and the closed metadata header stays in view.
#[cfg(all(feature = "native-capture", windows))]
#[test]
fn the_windows_capture_window_shows_several_preview_lines_and_the_metadata_header() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = rar_file_tab(&context, &fixture);
    let mut size = egui::vec2(960.0, 671.0);
    let first = file_tab_layout(&context, &mut workspace, size);
    size.y += 433.0 - first.available_height as f32;
    let layout = file_tab_layout(&context, &mut workspace, size);
    assert!(layout.available_height.abs_diff(433) <= 1, "{layout:?}");
    assert_eq!(layout.property_row_height, 22, "{layout:?}");
    assert!(layout.preview_height >= 100, "{layout:?}");
    assert!(layout.disclosure_in_view, "{layout:?}");
}

#[cfg(target_os = "macos")]
#[test]
fn narrow_native_inspector_preserves_the_open_preview_control() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    assert!(workspace.can_open_preview_window());
    workspace.inspector_width = 300.0;
    let zoom = 2.4;
    let size = egui::vec2(900.0, 608.0) / zoom;
    let frame = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    context.set_zoom_factor(zoom);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let control = workspace
        .native_preview_control()
        .expect("compact inspector reserves its AppKit Preview button");
    assert!(
        frame.contains_rect(control) && control.center().x > size.x * 0.77,
        "{control:?} outside the Inspector in {frame:?}"
    );
    assert!(painted_text_rect(&output, "Open Preview Window").is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn inspector_reserves_half_for_preview_and_scrolls_expanded_metadata() {
    let fixture = Fixture::new(b"preview.txt");
    let text = (0..100)
        .map(|row| format!("Preview row {row:03}\n"))
        .collect::<String>();
    fs::write(&fixture.path, stored_zip(b"preview.txt", text.as_bytes())).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.appearance = Appearance::Light;
    crate::appearance::apply(&context, Appearance::Light);
    context.all_styles_mut(|style| style.animation_time = 0.0);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.set_native_pane_scrollbars_always_visible(true);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let size = egui::vec2(1280.0, 620.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let inspector_left = size.x - workspace.native_side_pane_widths()[1];
    let knob_count = |output: &egui::FullOutput| {
        output
            .shapes
            .iter()
            .filter(|shape| {
                matches!(
                    &shape.shape,
                    egui::Shape::Rect(rect)
                        if rect.rect.left() >= inspector_left
                            && (rect.rect.width() - 6.0).abs() <= 0.01
                            && rect.rect.height() >= 26.0
                            && rect.fill == egui::Color32::BLACK.gamma_multiply(0.42)
                )
            })
            .count()
    };
    assert!(
        knob_count(&output) >= 1,
        "the preview uses the same idle knob as Files"
    );
    let (preview, preview_clip) =
        painted_text_rect(&output, "Preview row 000").expect("visible file text");
    let (properties, _) = painted_text_rect(&output, "Path").expect("properties below the preview");
    assert!(properties.top() >= preview_clip.bottom());
    let (metadata, clip) =
        painted_text_rect(&output, "Filename and archive metadata").expect("metadata disclosure");
    assert!(
        clip.contains_rect(metadata),
        "{metadata:?} outside {clip:?}"
    );
    assert!(painted_text_rect(&output, "Entry ID: 0").is_none());
    let fraction = (preview_clip.bottom() - preview.top()) / (clip.bottom() - preview.top());
    assert!(
        (0.39..0.58).contains(&fraction),
        "{fraction}: {preview:?} {preview_clip:?} {clip:?}"
    );
    assert!(
        workspace.native_preview_control().is_some(),
        "native open-preview control"
    );
    click_workspace(
        &context,
        &mut workspace,
        size,
        metadata.center(),
        egui::PointerButton::Primary,
        2,
    );
    let expanded = native_workspace_frame(&context, &mut workspace, size, 4, vec![]);
    assert!(
        knob_count(&expanded) >= 2,
        "the preview and Inspector each scroll"
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        5,
        vec![
            egui::Event::PointerMoved(metadata.center()),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -260.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let scrolled = native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
    let (detail, clip) = painted_text_rect(&scrolled, "Entry ID: 0").expect("expanded metadata");
    assert!(clip.intersects(detail));
}

#[test]
fn dragging_a_selection_rectangle_marks_items_in_every_archive_view() {
    use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};

    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"one.txt", b"one"),
            (b"two.txt", b"two"),
            (b"three.txt", b"three"),
        ]),
    )
    .unwrap();
    for mode in ViewMode::ALL {
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.open(fixture.path.clone(), &context);
        finish_job(&mut workspace);
        workspace.set_view(mode, &context);
        finish_job(&mut workspace);
        let render = |workspace: &mut ArchiveWorkspace, events| {
            let mut output = context.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0))),
                    events,
                    ..RawInput::default()
                },
                |ui| workspace.show(ui),
            );
            output.textures_delta.clear();
        };
        render(&mut workspace, vec![]);
        let lane = &workspace.marquee_lanes[0];
        let visible = lane.viewport;
        let footprint = lane.footprint().intersect(visible);
        let origin = pos2(
            footprint.right().min(visible.right()) - 8.0,
            visible.bottom() - 12.0,
        );
        let tip = pos2(footprint.left() + 4.0, footprint.top() + 3.0);
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        render(&mut workspace, vec![Event::PointerMoved(origin)]);
        render(&mut workspace, vec![press(origin, true)]);
        render(&mut workspace, vec![Event::PointerMoved(tip)]);
        assert_eq!(
            workspace.selection_count(),
            3,
            "live marquee in {mode:?}, lanes {:?}, footprint {footprint:?}, start {origin:?}, end {tip:?}, active {}",
            workspace
                .marquee_lanes
                .iter()
                .map(|lane| lane.viewport)
                .collect::<Vec<_>>(),
            workspace.marquee.is_some()
        );
        render(&mut workspace, vec![press(tip, false)]);
        assert_eq!(
            workspace.selection_count(),
            3,
            "finished marquee in {mode:?}"
        );
        assert!(workspace.marquee.is_none());
    }
}

#[test]
fn archive_marquee_scrolls_in_both_directions_and_survives_pointer_exit() {
    use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};

    let fixture = Fixture::new(b"unused.txt");
    let names: Vec<_> = (0..100)
        .map(|index| format!("file-{index:03}.txt"))
        .collect();
    let entries: Vec<_> = names
        .iter()
        .map(|name| (name.as_bytes(), b"text".as_slice()))
        .collect();
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let mut time = 0.0;
    let mut render = |workspace: &mut ArchiveWorkspace, events: Vec<Event>| {
        time += 1.0 / 30.0;
        let focused = !events.contains(&Event::WindowFocused(false));
        let mut output = context.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 540.0))),
                time: Some(time),
                focused,
                events,
                ..Default::default()
            },
            |ui| workspace.show(ui),
        );
        output.textures_delta.clear();
    };
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    render(&mut workspace, vec![]);
    render(&mut workspace, vec![]);
    let viewport = workspace.marquee_lanes[0].viewport;
    let screens = workspace.visible_rows.len() * 2;
    for downward in [true, false] {
        let before = workspace.visible_rows.start;
        let (start_y, end_y) = if downward {
            (viewport.top() + 38.0, viewport.bottom() + 35.0)
        } else {
            (viewport.bottom() - 38.0, viewport.top() - 35.0)
        };
        // Start on the body of a row away from its file name and icon.
        let start = pos2(viewport.right() - 20.0, start_y);
        let end = pos2(viewport.right() - 58.0, end_y);
        render(&mut workspace, vec![Event::PointerMoved(start)]);
        render(&mut workspace, vec![press(start, true)]);
        render(&mut workspace, vec![Event::PointerMoved(end)]);
        assert!(
            workspace.marquee.is_some(),
            "whitespace in a row starts selection"
        );
        // The Inspector and file rows are drawn before the held rectangle
        // computes the next selection for the following frame.
        #[cfg(target_os = "macos")]
        let mut painted = workspace.selection_count();
        render(&mut workspace, vec![]);
        for _ in 0..70 {
            #[cfg(target_os = "macos")]
            let last = std::mem::replace(&mut painted, workspace.selection_count());
            render(&mut workspace, vec![]);
            #[cfg(target_os = "macos")]
            assert_eq!(
                workspace.native_archive_selection().map(|(count, _)| count),
                (last != 0).then_some(last),
                "macOS shows the path bar one frame before the rows"
            );
        }
        let after = workspace.visible_rows.start;
        assert!(
            if downward {
                after > before
            } else {
                after < before
            },
            "edge should scroll. Before {before}, after {after}"
        );
        assert!(
            workspace.selection_count() > screens,
            "selection must cover more than two screens"
        );
        let selected = workspace.selection_count();
        render(&mut workspace, vec![Event::PointerGone]);
        assert!(
            workspace.marquee.is_some(),
            "leaving the window preserves an active drag"
        );
        assert!(workspace.selection_count() >= selected);
        render(&mut workspace, vec![press(end, false)]);
        assert!(workspace.marquee.is_none());
        #[cfg(target_os = "macos")]
        assert_eq!(
            workspace.native_archive_selection().unwrap().0,
            workspace.selection_count(),
            "release must publish the committed selection"
        );
        assert!(
            workspace.selection_count() >= selected,
            "release outside keeps the marks"
        );
    }

    let prior = workspace.selected_keys();
    let start = viewport.right_center() - vec2(20.0, 0.0);
    let end = start - vec2(30.0, 90.0);
    render(&mut workspace, vec![Event::PointerMoved(start)]);
    render(&mut workspace, vec![press(start, true)]);
    render(&mut workspace, vec![Event::PointerMoved(end)]);
    assert!(workspace.marquee.is_some());
    render(&mut workspace, vec![Event::WindowFocused(false)]);
    assert!(workspace.marquee.is_none());
    assert_eq!(
        workspace.selected_keys(),
        prior,
        "switching apps cancels the gesture"
    );
}

#[test]
fn a_released_marquee_covers_every_row_in_view() {
    use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};

    let fixture = Fixture::new(b"unused.txt");
    let names: Vec<_> = (0..200)
        .map(|index| format!("file-{index:03}.txt"))
        .collect();
    let entries: Vec<_> = names
        .iter()
        .map(|name| (name.as_bytes(), b"text".as_slice()))
        .collect();
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    // The slower the frames, the farther the list moves in one of them.
    for mode in ViewMode::ALL {
        // With Shift the press may also land on an icon.
        let modifiers = if mode == ViewMode::Icons {
            Modifiers::SHIFT
        } else {
            Modifiers::NONE
        };
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        for (frame, held) in [(1.0 / 120.0, 20..23), (0.071, 12..15)] {
            let context = egui::Context::default();
            let mut workspace = opened_workspace(&fixture, &context);
            workspace.set_view(mode, &context);
            finish_job(&mut workspace);
            let mut time = 0.0;
            let mut render = |workspace: &mut ArchiveWorkspace, events: Vec<Event>| {
                time += frame;
                let mut output = context.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 540.0))),
                        time: Some(time),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ui| workspace.show(ui),
                );
                output.textures_delta.clear();
            };
            render(&mut workspace, vec![Event::ModifiersChanged(modifiers)]);
            render(&mut workspace, vec![]);
            for held in held {
                for downward in [true, false] {
                    let lane = &workspace.marquee_lanes[0];
                    let (viewport, before) = (lane.viewport, lane.footprint().top());
                    let (start_y, end_y) = if downward {
                        (viewport.top() + 38.0, viewport.bottom() + 35.0)
                    } else {
                        (viewport.bottom() - 38.0, viewport.top() - 35.0)
                    };
                    let start = pos2(viewport.right() - 20.0, start_y);
                    let end = pos2(viewport.right() - 58.0, end_y);
                    render(&mut workspace, vec![Event::PointerMoved(start)]);
                    render(&mut workspace, vec![press(start, true)]);
                    render(&mut workspace, vec![Event::PointerMoved(end)]);
                    assert!(workspace.marquee.is_some(), "{mode:?}");
                    for _ in 0..held {
                        render(&mut workspace, vec![]);
                    }
                    render(&mut workspace, vec![press(end, false)]);
                    assert!(workspace.marquee.is_none());
                    let released = workspace.marquee_lanes[0].footprint().top();
                    assert_ne!(released, before, "the edge scrolls {mode:?}");
                    for _ in 0..4 {
                        render(&mut workspace, vec![]);
                    }
                    let place = format!("{mode:?}, frame {frame}, held {held}, down {downward}");
                    let lane = &workspace.marquee_lanes[0];
                    assert_eq!(
                        lane.footprint().top(),
                        released,
                        "moved after release, {place}"
                    );
                    if matches!(
                        mode,
                        ViewMode::Outline | ViewMode::List | ViewMode::FlatList
                    ) {
                        let row = |y: f32| ((y - released) / METRICS.list_row) as usize;
                        let anchor = row(start.y + released - before);
                        let edge = if downward {
                            row(viewport.bottom() - 0.01)
                        } else {
                            row(viewport.top() + 0.01)
                        };
                        assert_eq!(
                            workspace.selection_count(),
                            anchor.abs_diff(edge) + 1,
                            "rows {anchor} to {edge}, {place}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn progress_shows_bytes_alone_when_the_total_is_unknown() {
    // A gzip stream records no size: never "of 0 B".
    assert_eq!(bytes_progress(3 * 1024 * 1024, 0), "3.0 MiB");
    assert_eq!(
        bytes_progress(3 * 1024 * 1024, 8 * 1024 * 1024),
        "3.0 MiB of 8.0 MiB"
    );
    // A recorded size that the data passes is not a total either.
    assert_eq!(bytes_progress(2048, 1024), "2.0 KiB");
}

#[test]
fn metadata_that_fits_its_own_font_is_not_shortened_to_fit_the_body_font() {
    let context = egui::Context::default();
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        let text = "12 September 2026";
        let size = METRICS.body - 2.0;
        let color = egui::Color32::WHITE;
        let width = ui
            .painter()
            .layout_no_wrap(text.into(), typography::regular(size), color)
            .size()
            .x;
        let cell = egui::Rect::from_min_size(
            ui.cursor().min,
            egui::vec2(width + 2.0 * CELL_HORIZONTAL_INSET + 0.1, 32.0),
        );
        let label = paint_elided_cell(ui, cell, text, color, false, Elision::End, size);
        assert!(
            (label.width() - width).abs() < 0.1,
            "{label:?} should fit {width}"
        );
    });
    output.textures_delta.clear();
}

#[test]
fn cell_text_that_does_not_fit_ends_or_breaks_with_an_ellipsis() {
    let context = egui::Context::default();
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        let measure = |text: &str| {
            ui.fonts_mut(|fonts| {
                fonts
                    .layout_no_wrap(
                        text.to_owned(),
                        typography::regular(METRICS.body),
                        egui::Color32::WHITE,
                    )
                    .size()
                    .x
            })
        };
        let name = "2026-11-29.txt";
        let full = measure(name);
        assert_eq!(elide(ui, name, full, Elision::End), name);
        assert_eq!(elide(ui, name, full + 10.0, Elision::Middle), name);

        let width = full * 0.7;
        let end = elide(ui, name, width, Elision::End);
        assert!(
            end.ends_with('…') && name.starts_with(end.trim_end_matches('…')),
            "{end}"
        );
        assert!(measure(&end) <= width, "{end}");
        let middle = elide(ui, name, width, Elision::Middle);
        let (head, tail) = middle.split_once('…').expect("ellipsis");
        assert!(name.starts_with(head) && name.ends_with(tail), "{middle}");
        assert!(
            tail.ends_with(".txt") || tail.len() >= head.len() - 1,
            "{middle}"
        );
        assert!(measure(&middle) <= width, "{middle}");
        // One more character would no longer fit.
        assert!(measure(&format!("{}…", &name[..end.len() - '…'.len_utf8() + 1])) > width);

        // Cuts fall between characters, never inside one.
        let wide = "Привет 𐐷 мир.txt";
        for share in [0.2, 0.5, 0.8] {
            for elision in [Elision::End, Elision::Middle] {
                let cut = elide(ui, wide, measure(wide) * share, elision);
                assert!(cut.contains('…'), "{cut}");
            }
        }
        assert_eq!(elide(ui, name, 0.0, Elision::Middle), "…");
    });
    output.textures_delta.clear();
}

/// #676 and #677: every drawn Tab stop has a name and the role a screen
/// reader should announce.
#[test]
fn archive_controls_have_names_and_roles() {
    use egui::accesskit::{Action, Role};

    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let fixture = Fixture::new(b"selected.txt");
    let mut workspace = ArchiveWorkspace {
        document: Some(fixture.document()),
        show_search: true,
        show_inspector: true,
        ..ArchiveWorkspace::default()
    };
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, Vec::new());
    let output = native_workspace_frame(&context, &mut workspace, size, 2, Vec::new());
    let update = output.platform_output.accesskit_update.unwrap();
    let named = |label: &str, role: Role| {
        update
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label) && node.role() == role)
            .map(|(_, node)| node.clone())
            .unwrap_or_else(|| panic!("no {role:?} named {label}"))
    };

    named("Search archive", Role::TextInput);
    // macOS draws no Inspector tabs without its native toolbar.
    if workspace.uses_inspector_tabs() {
        for (tab, selected) in [("File", true), ("Info", false), ("Hex", false)] {
            assert_eq!(named(tab, Role::Tab).is_selected(), Some(selected), "{tab}");
        }
        named("Inspector", Role::TabList);
    }

    let unnamed: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, node)| {
            node.supports_action(Action::Focus)
                && !node.is_hidden()
                && node.label().is_none_or(str::is_empty)
                && node.value().is_none_or(str::is_empty)
        })
        .map(|(_, node)| format!("{:?}", node.role()))
        .collect();
    assert!(unnamed.is_empty(), "unnamed Tab stops: {unnamed:?}");

    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        },
        |ui| workspace.desktop_toolbar(ui),
    );
    output.textures_delta.clear();
    let update = output.platform_output.accesskit_update.unwrap();
    let commands: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::Button)
        .map(|(_, node)| (node.label().unwrap_or_default().to_owned(), node.toggled()))
        .collect();
    assert!(
        commands.iter().any(|(label, _)| label == "Open"),
        "{commands:?}"
    );
    assert!(
        commands.iter().all(|(_, toggled)| toggled.is_none()),
        "a command is not a toggle: {commands:?}"
    );
}

/// A flat list counts its rows for the screen reader, and each row reports
/// its place and selection without a toggle (#688).
#[test]
fn the_flat_archive_list_reports_row_positions_and_selection() {
    use egui::accesskit::Role;

    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"first.txt", b"one"), (b"second.txt", b"two")]),
    )
    .unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::List, &context);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::NONE, &context);
    let size = egui::vec2(1100.0, 700.0);
    native_workspace_frame(&context, &mut workspace, size, 1, Vec::new());
    let output = native_workspace_frame(&context, &mut workspace, size, 2, Vec::new());
    let update = output.platform_output.accesskit_update.unwrap();
    let (list_role, row_role) = super::archive_list_roles(false);
    let (_, list) = update
        .nodes
        .iter()
        .find(|(_, node)| node.role() == list_role && node.label() == Some("Archive contents"))
        .expect("a named archive list");
    assert_eq!(list.size_of_set(), Some(2));
    assert!(list.is_multiselectable());
    // One element takes the focus and holds the rows, so a client that looks
    // the list up by name finds both.
    let named = update
        .nodes
        .iter()
        .filter(|(_, node)| node.label() == Some("Archive contents"))
        .collect::<Vec<_>>();
    let [(list_id, _)] = named[..] else {
        panic!("one element has the list's name: {named:?}");
    };
    assert_eq!(
        *list_id,
        super::pane_focus::Pane::Archive.id().accesskit_id()
    );
    for (id, node) in &update.nodes {
        if node.role() == row_role {
            assert!(holds(&update, *list_id, *id), "{:?}", node.label());
        }
    }
    let row = |label: &str| {
        update
            .nodes
            .iter()
            .find(|(_, node)| node.role() == row_role && node.label() == Some(label))
            .map(|(_, node)| node.clone())
            .unwrap_or_else(|| panic!("missing row {label}"))
    };
    for (index, label, selected) in [(0, "first.txt", false), (1, "second.txt", true)] {
        let node = row(label);
        assert_eq!(node.position_in_set(), Some(index), "{label}");
        assert_eq!(node.is_selected(), Some(selected), "{label}");
        assert_eq!(node.toggled(), None, "{label}");
    }
    if !cfg!(target_os = "linux") {
        assert_ne!(row_role, Role::Row, "UI Automation selects no Row");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_selected_rows_speak_selection_without_changing_their_names() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"first.txt", b"one"),
            (b"second.txt", b"two"),
            (b"third.txt", b"three"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::Outline, &context);
    finish_job(&mut workspace);
    let size = egui::vec2(1100.0, 700.0);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::SHIFT, &context);
    for pass in [1, 3] {
        native_workspace_frame(&context, &mut workspace, size, pass, Vec::new());
        let output = native_workspace_frame(&context, &mut workspace, size, pass + 1, Vec::new());
        let update = output.platform_output.accesskit_update.unwrap();
        for label in ["first.txt", "second.txt", "third.txt"] {
            let (_, row) = update
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label) && node.is_selected().is_some())
                .unwrap_or_else(|| panic!("missing row {label}"));
            let selected = if pass == 1 {
                label != "third.txt"
            } else {
                label == "third.txt"
            };
            assert_eq!(row.is_selected(), Some(selected));
            let detail = row.description().unwrap_or_default();
            assert_eq!(
                detail.starts_with("Selected. "),
                selected,
                "{label} {detail}"
            );
            if selected {
                assert!(detail.contains(label));
            }
        }
        workspace.select_row_key(&RowKey::Entry(2), egui::Modifiers::NONE, &context);
    }
}

/// #712: rows are not Tab stops, but a client may focus one. The list then
/// has the focus and the row is the one it follows.
#[test]
fn an_accessibility_focus_request_moves_the_list_to_the_row() {
    use egui::accesskit::{Action, ActionRequest, TreeId};

    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"first.txt", b"one"), (b"second.txt", b"two")]),
    )
    .unwrap();
    for mode in [ViewMode::List, ViewMode::Outline, ViewMode::Icons] {
        let context = egui::Context::default();
        configure_style(&context);
        context.enable_accesskit();
        let mut workspace = opened_workspace(&fixture, &context);
        workspace.set_view(mode, &context);
        finish_job(&mut workspace);
        workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
        let size = egui::vec2(1100.0, 700.0);
        native_workspace_frame(&context, &mut workspace, size, 1, Vec::new());
        let output = native_workspace_frame(&context, &mut workspace, size, 2, Vec::new());
        let update = output.platform_output.accesskit_update.unwrap();
        let (second, node) = update
            .nodes
            .iter()
            .find(|(_, node)| {
                node.label() == Some("second.txt") && node.is_selected() == Some(false)
            })
            .unwrap_or_else(|| panic!("the second item in {mode:?}"));
        assert!(node.supports_action(Action::Focus), "{mode:?}");
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            3,
            vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Focus,
                target_tree: TreeId::ROOT,
                target_node: *second,
                data: None,
            })],
        );
        let output = native_workspace_frame(&context, &mut workspace, size, 4, Vec::new());
        let update = output.platform_output.accesskit_update.unwrap();
        let list = super::pane_focus::Pane::Archive.id().accesskit_id();
        assert_eq!(update.focus, list, "{mode:?}");
        let (_, list) = update.nodes.iter().find(|(id, _)| *id == list).unwrap();
        assert_eq!(list.active_descendant(), Some(*second), "{mode:?}");
        assert!(workspace.row_selected(&RowKey::Entry(1)), "{mode:?}");
        assert_eq!(workspace.selection_count(), 1, "{mode:?}");
    }
}

/// Whether an accessibility node is inside another.
fn holds(
    update: &egui::accesskit::TreeUpdate,
    container: egui::accesskit::NodeId,
    id: egui::accesskit::NodeId,
) -> bool {
    update
        .nodes
        .iter()
        .find(|(node, _)| *node == container)
        .is_some_and(|(_, node)| {
            node.children()
                .iter()
                .any(|child| *child == id || holds(update, *child, id))
        })
}

/// Each Tab stop over 30 presses of Tab: the focused node's role and name,
/// and the role and name of the node a screen reader follows inside it.
type TabStop = (
    egui::accesskit::Role,
    String,
    Option<(egui::accesskit::Role, String)>,
);

fn tab_stops(
    context: &egui::Context,
    workspace: &mut ArchiveWorkspace,
    size: egui::Vec2,
    modifiers: egui::Modifiers,
) -> Vec<TabStop> {
    let tab = egui::Event::Key {
        key: egui::Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let mut stops = Vec::new();
    // Time goes on from the earlier frames.
    let start = if modifiers.shift { 2 } else { 62 };
    for frame in 0..60 {
        let events = if frame % 2 == 0 {
            vec![tab.clone()]
        } else {
            Vec::new()
        };
        let output = native_workspace_frame(context, workspace, size, start + frame, events);
        if frame % 2 == 0 {
            continue;
        }
        let update = output.platform_output.accesskit_update.unwrap();
        let node = |id| {
            update
                .nodes
                .iter()
                .find(|(node_id, _)| *node_id == id)
                .map(|(_, node)| node)
        };
        let Some(focus) = node(update.focus) else {
            continue;
        };
        let inside = focus
            .active_descendant()
            .and_then(node)
            .map(|inside| (inside.role(), inside.label().unwrap_or_default().to_owned()));
        stops.push((
            focus.role(),
            focus.label().unwrap_or_default().to_owned(),
            inside,
        ));
    }
    stops
}

#[test]
fn the_archive_list_is_one_tab_stop_with_the_selected_row_inside() {
    use egui::accesskit::Role;

    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Docs/Guide.txt", b"guide"),
            (b"first.txt", b"one"),
            (b"second.txt", b"two"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::Outline, &context);
    finish_job(&mut workspace);
    workspace.show_inspector = true;
    let size = egui::vec2(1100.0, 700.0);
    native_workspace_frame(&context, &mut workspace, size, 1, Vec::new());
    let first = workspace
        .rows
        .iter()
        .position(|row| row.entry.is_some() && row.depth == 0)
        .expect("a file row");
    workspace.select_row(first, egui::Modifiers::NONE);
    // A click on a row leaves no widget focused, and the first Shift-Tab
    // already goes to the stop before the list.
    assert_eq!(context.memory(|memory| memory.focused()), None);
    let back = tab_stops(&context, &mut workspace, size, egui::Modifiers::SHIFT);
    assert_eq!(back[0].1, "fixture.zip", "{back:?}");
    context.memory_mut(|memory| {
        if let Some(focused) = memory.focused() {
            memory.surrender_focus(focused);
        }
    });
    let stops = tab_stops(&context, &mut workspace, size, egui::Modifiers::NONE);
    let (list_role, row_role) = super::archive_list_roles(true);
    assert!(
        !stops.iter().any(|(role, _, _)| matches!(
            role,
            Role::Row | Role::TreeItem | Role::ListBoxOption | Role::ColumnHeader
        ) || *role == row_role),
        "rows and column headers are not Tab stops: {stops:?}"
    );
    assert!(
        !stops
            .iter()
            .any(|(_, name, _)| name.starts_with("Expand ") || name.starts_with("Collapse ")),
        "disclosure buttons are not Tab stops: {stops:?}"
    );
    let list = stops
        .iter()
        .filter(|(role, name, _)| *role == list_role && name == "Archive contents")
        .collect::<Vec<_>>();
    assert!(!list.is_empty(), "the list is a Tab stop: {stops:?}");
    assert!(
        list.iter().all(|(_, _, inside)| inside
            .as_ref()
            .is_some_and(|(role, name)| *role == row_role && name.starts_with("first.txt"))),
        "a reader follows the selected row inside the list (#681): {list:?}"
    );
    // The location bar's archive name leads to the list; the path bar
    // below the list is not a second stop with the same name.
    let location = stops
        .iter()
        .position(|(role, name, _)| *role == Role::Button && name == "fixture.zip")
        .expect("the location bar");
    assert_eq!(stops[location + 1].1, "Archive contents", "{stops:?}");
    // Shift-Tab visits the same stops in the other order, each once.
    let list = back
        .iter()
        .position(|(_, name, _)| name == "Archive contents")
        .expect("the list, going back");
    assert_eq!(back[list + 1].1, "fixture.zip", "{back:?}");
    assert!(
        location == 0 || stops[location - 1].1 != "fixture.zip",
        "{stops:?}"
    );
}

/// A Files row for the tests of the Files tree.
fn files_row(path: &Path, label: &str, depth: usize, kind: FavoritesRowKind) -> FavoritesRow {
    FavoritesRow {
        root_id: egui::Id::NULL,
        path: path.to_owned(),
        label: label.into(),
        depth,
        kind,
        status: None,
    }
}

#[test]
fn the_files_pane_is_one_tab_stop_with_its_folders_in_a_tree() {
    use egui::accesskit::Role;

    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_sidebar = true;
    workspace.show_inspector = true;
    let home = fixture.path.parent().unwrap();
    let folder = |expanded| FavoritesRowKind::Directory {
        expanded,
        count: None,
    };
    workspace.favorites_rows = vec![
        files_row(&home.join("Desktop"), "Desktop", 0, folder(false)),
        files_row(&home.join("Downloads"), "Downloads", 0, folder(true)),
        files_row(
            &home.join("Downloads"),
            "No archives",
            1,
            FavoritesRowKind::Notice,
        ),
        files_row(home, "Home", 0, folder(true)),
        files_row(
            &fixture.path,
            "Field Notes.zip",
            1,
            FavoritesRowKind::Archive,
        ),
    ];
    workspace.selected_place = Some(home.join("Downloads"));
    let size = egui::vec2(1100.0, 700.0);
    native_workspace_frame(&context, &mut workspace, size, 1, Vec::new());
    let stops = tab_stops(&context, &mut workspace, size, egui::Modifiers::NONE);
    assert!(
        !stops.iter().any(
            |(role, name, _)| matches!(role, Role::TreeItem | Role::Label) || name == "No archives"
        ),
        "Files items and notices are not Tab stops: {stops:?}"
    );
    let files = stops
        .iter()
        .filter(|(role, name, _)| *role == Role::Tree && name == "Files")
        .collect::<Vec<_>>();
    assert!(!files.is_empty(), "the Files tree is a Tab stop: {stops:?}");
    assert!(
        files.iter().all(
            |(_, _, inside)| inside.as_ref() == Some(&(Role::TreeItem, "Downloads".to_owned()))
        ),
        "a reader follows the selected folder inside the tree: {files:?}"
    );
    // The tree comes after the Files footer and before the next pane.
    let tree = stops
        .iter()
        .position(|(role, name, _)| *role == Role::Tree && name == "Files")
        .unwrap();
    assert!(
        stops[..tree]
            .iter()
            .rev()
            .take_while(|(role, name, _)| !(*role == Role::Tree && name == "Files"))
            .any(|(_, name, _)| {
                let name = name.to_lowercase();
                name.contains("pin folder") || name.contains("search files")
            }),
        "{stops:?}"
    );

    let output = native_workspace_frame(&context, &mut workspace, size, 130, Vec::new());
    let update = output.platform_output.accesskit_update.unwrap();
    let (tree_id, tree) = update
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::Tree && node.label() == Some("Files"))
        .expect("the Files tree");
    assert_eq!(tree.size_of_set(), Some(4), "notices are not counted");
    let item = |name: &str| {
        update
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(name))
            .map(|(_, node)| node)
            .unwrap_or_else(|| panic!("{name}"))
    };
    let downloads = item("Downloads");
    assert_eq!(downloads.role(), Role::TreeItem);
    assert_eq!(downloads.level(), Some(0));
    assert_eq!(downloads.position_in_set(), Some(1));
    assert_eq!(downloads.is_expanded(), Some(true));
    let archive = item("Field Notes.zip");
    assert_eq!(archive.level(), Some(1));
    assert_eq!(archive.position_in_set(), Some(3));
    assert_eq!(archive.is_expanded(), None, "an archive is a leaf");
    if !cfg!(target_os = "macos") {
        assert_eq!(downloads.is_selected(), Some(true));
        assert_eq!(item("Desktop").is_selected(), Some(false));
        assert_eq!(archive.is_selected(), Some(false), "one selected item");
    }
    assert_eq!(archive.description(), Some("Open in this window"));
    // AppKit reads a label's text as its value.
    let notice = update
        .nodes
        .iter()
        .map(|(_, node)| node)
        .find(|node| [node.label(), node.value()].contains(&Some("No archives")))
        .expect("the notice");
    assert_eq!(notice.role(), Role::Label);
    assert!(!notice.supports_action(egui::accesskit::Action::Click));
    let named = update
        .nodes
        .iter()
        .filter(|(_, node)| {
            matches!(node.role(), Role::Tree | Role::Pane) && node.label() == Some("Files")
        })
        .count();
    assert_eq!(named, 1, "one element takes the focus and holds the items");
    for name in ["Desktop", "Downloads", "Home", "Field Notes.zip"] {
        let (id, _) = update
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::TreeItem && node.label() == Some(name))
            .unwrap();
        assert!(holds(&update, *tree_id, *id), "{name}");
    }
}

#[test]
fn tab_into_the_files_tree_shows_the_item_it_lands_on() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_sidebar = true;
    workspace.filesystem =
        Some(FilesystemBrowser::without_platform_places(context.clone()).unwrap());
    let home = fixture.path.parent().unwrap();
    let places = (0..60)
        .map(|index| {
            let label = format!("Place {index:02}");
            let path = home.join(&label);
            fs::create_dir(&path).unwrap();
            FavoritePlace { path, label }
        })
        .collect::<Vec<_>>();
    workspace
        .filesystem
        .as_mut()
        .unwrap()
        .set_custom_places(&places)
        .unwrap();
    let size = egui::vec2(1100.0, 500.0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while workspace.favorites_rows.len() < places.len()
        || workspace.filesystem.as_ref().unwrap().roots_pending()
    {
        native_workspace_frame(&context, &mut workspace, size, 1, Vec::new());
        assert!(std::time::Instant::now() < deadline, "the places appear");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let landed_on = |output: egui::FullOutput| {
        let update = output.platform_output.accesskit_update.unwrap();
        let pane = super::pane_focus::Pane::Files.id().accesskit_id();
        assert_eq!(update.focus, pane);
        let node = |id| {
            update
                .nodes
                .iter()
                .find(|(node_id, _)| *node_id == id)
                .map(|(_, node)| node)
        };
        node(pane)?
            .active_descendant()
            .and_then(node)?
            .label()
            .map(str::to_owned)
    };
    // The keyboard starts at the selected folder, which is out of view.
    let last = places.last().unwrap();
    workspace.selected_place = Some(last.path.clone());
    let focus = |context: &egui::Context| {
        context.memory_mut(|memory| memory.request_focus(super::pane_focus::Pane::Files.id()));
    };
    focus(&context);
    // The tree scrolls to the item in an animation.
    let settle = |workspace: &mut ArchiveWorkspace, frame: u32| {
        for step in 0..12 {
            native_workspace_frame(&context, workspace, size, frame + step, Vec::new());
        }
        native_workspace_frame(&context, workspace, size, frame + 12, Vec::new())
    };
    let output = settle(&mut workspace, 2);
    assert_eq!(landed_on(output).as_ref(), Some(&last.label));

    // The same when the tree was scrolled away since the keyboard left it.
    context.memory_mut(|memory| {
        memory.surrender_focus(super::pane_focus::Pane::Files.id());
    });
    workspace.files_cursor = Some(FilesCursor::of(&workspace.favorites_rows[0]));
    settle(&mut workspace, 20);
    focus(&context);
    let output = settle(&mut workspace, 40);
    assert_eq!(landed_on(output).as_ref(), Some(&places[0].label));
}

/// A workspace with two folders in Files, two files in the archive and the
/// Inspector.
fn workspace_with_three_panes(fixture: &Fixture, context: &egui::Context) -> ArchiveWorkspace {
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"first.txt", b"one"), (b"second.txt", b"two")]),
    )
    .unwrap();
    configure_style(context);
    let mut workspace = opened_workspace(fixture, context);
    workspace.show_sidebar = true;
    workspace.show_inspector = true;
    let home = fixture.path.parent().unwrap();
    let folder = |label: &str| {
        let kind = FavoritesRowKind::Directory {
            expanded: false,
            count: None,
        };
        files_row(&home.join(label), label, 0, kind)
    };
    workspace.favorites_rows = vec![folder("Desktop"), folder("Downloads")];
    workspace
}

#[test]
fn a_click_in_the_files_tree_gives_it_the_keyboard() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_three_panes(&fixture, &context);
    let size = egui::vec2(1100.0, 700.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let desktop = painted_text_rect(&output, "Desktop").unwrap().0.center();
    let primary = egui::PointerButton::Primary;
    click_workspace(&context, &mut workspace, size, desktop, primary, 3);
    let files = super::pane_focus::Pane::Files.id();
    assert_eq!(context.memory(|memory| memory.focused()), Some(files));
    let ring = |output: &egui::FullOutput, name: &str| {
        let row = painted_text_rect(output, name).unwrap().0.center();
        output.shapes.iter().any(|clipped| match &clipped.shape {
            egui::Shape::Rect(shape) => {
                shape.stroke.width > 0.0 && shape.rect.contains(row) && shape.rect.height() < 40.0
            }
            _ => false,
        })
    };
    let clicked = native_workspace_frame(&context, &mut workspace, size, 9, vec![]);
    assert!(!ring(&clicked, "Desktop"));
    let down = archive_key(egui::Key::ArrowDown, egui::Modifiers::NONE);
    native_workspace_frame(&context, &mut workspace, size, 10, down);
    let cursor = workspace.files_cursor.clone();
    assert!(cursor == Some(FilesCursor::of(&workspace.favorites_rows[1])));
    assert_eq!(workspace.selection_count(), 0);
    // The first key after the click brings the focus ring back (#725).
    let moved = native_workspace_frame(&context, &mut workspace, size, 11, vec![]);
    let name = workspace.favorites_rows[1].label.clone();
    assert!(ring(&moved, &name));
}

#[test]
fn a_click_on_a_row_takes_the_keyboard_from_another_pane() {
    use super::pane_focus::Pane;

    for pane in [Pane::Files, Pane::Inspector] {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = workspace_with_three_panes(&fixture, &context);
        let size = egui::vec2(1100.0, 700.0);
        native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
        context.memory_mut(|memory| memory.request_focus(pane.id()));
        native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
        let output = native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
        assert!(!workspace.archive_receives_navigation(&context));
        let row = painted_text_rect(&output, "first.txt").unwrap().0.center();
        let primary = egui::PointerButton::Primary;
        click_workspace(&context, &mut workspace, size, row, primary, 4);
        finish_job(&mut workspace);
        assert!(workspace.row_selected(&RowKey::Entry(0)));
        assert!(workspace.archive_receives_navigation(&context));
        let down = archive_key(egui::Key::ArrowDown, egui::Modifiers::NONE);
        native_workspace_frame(&context, &mut workspace, size, 10, down);
        finish_job(&mut workspace);
        assert!(workspace.row_selected(&RowKey::Entry(1)));
    }
}

/// Tab enters and leaves each AppKit control at its place in the window, in
/// both directions and with or without "Keyboard navigation" (#718).
#[cfg(target_os = "macos")]
#[test]
fn tab_enters_and_leaves_the_appkit_controls_at_their_places() {
    use super::pane_focus::Pane;
    use NativeControl::{ArchivePath, FilesRefresh, FilesSearch, InspectorTabs};

    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = workspace_with_three_panes(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.selected_place = Some(fixture.path.parent().unwrap().join("Desktop"));
    let size = egui::vec2(1100.0, 700.0);
    let frame = |workspace: &mut ArchiveWorkspace, events| {
        native_workspace_frame(&context, workspace, size, 1, events)
    };
    // Where the keyboard is once the host has placed it.
    let settle = |workspace: &mut ArchiveWorkspace| {
        frame(workspace, vec![]);
        let output = frame(workspace, vec![]);
        let mut native = None;
        workspace.enter_native_control(&context, |control| {
            native = Some(control);
            true
        });
        workspace.try_focus_native_files_search(&context, || {
            native = Some(FilesSearch);
            true
        });
        // The field has no editor in this test.
        workspace.set_native_text_editing(false);
        workspace.set_native_files_search_focused(false);
        let focused = context.memory(|memory| memory.focused());
        match (native, focused) {
            (Some(control), None) => Ok(control),
            (None, Some(id)) if id == Pane::Files.id() => Err("Files tree".to_owned()),
            (None, Some(id)) if id == Pane::Archive.id() => Err("Archive list".to_owned()),
            (None, Some(id)) => {
                let update = output.platform_output.accesskit_update.unwrap();
                let node = update
                    .nodes
                    .iter()
                    .find(|(node, _)| *node == id.accesskit_id());
                Err(node.unwrap().1.label().unwrap_or_default().to_owned())
            }
            both => panic!("two places have the keyboard, or none: {both:?}"),
        }
    };
    let trail = |workspace: &mut ArchiveWorkspace| {
        context.memory_mut(|memory| memory.request_focus(Pane::Archive.id()));
        let mut stops = vec![settle(workspace)];
        while stops.len() < 40 {
            match &stops[stops.len() - 1] {
                // AppKit has the key; the host passes it on.
                Ok(control) => workspace.leave_native_control(*control, true, &context),
                Err(_) => {
                    frame(
                        workspace,
                        archive_key(egui::Key::Tab, egui::Modifiers::NONE),
                    );
                }
            }
            let stop = settle(workspace);
            if stop == stops[0] {
                break;
            }
            stops.push(stop);
        }
        stops
    };
    for _ in 0..3 {
        frame(&mut workspace, vec![]);
    }
    let drawn = |label: &str| Err(label.to_owned());
    let stops = [
        drawn("Archive list"),
        Ok(ArchivePath),
        Ok(FilesSearch),
        Ok(FilesRefresh),
        drawn("Pin Folder to Sidebar"),
        drawn("Files tree"),
        drawn("Files divider"),
        Ok(InspectorTabs),
        drawn("Comment"),
        drawn("Archive metadata"),
        drawn("Inspector divider"),
        drawn("fixture.zip"),
    ];
    workspace.set_native_keyboard_navigation(true);
    assert_eq!(trail(&mut workspace), stops);
    // Without the setting only the text field is a stop.
    workspace.set_native_keyboard_navigation(false);
    let without_buttons = stops
        .iter()
        .filter(|stop| stop.is_err() || **stop == Ok(FilesSearch))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(trail(&mut workspace), without_buttons);

    // Any control can have the keyboard, with or without the setting, because
    // VoiceOver gives it to the control under its cursor.
    for navigation in [false, true] {
        workspace.set_native_keyboard_navigation(navigation);
        for (index, stop) in stops.iter().enumerate() {
            let Ok(control) = stop else { continue };
            let is_stop = |stop: &&Result<NativeControl, String>| {
                navigation || stop.is_err() || **stop == Ok(FilesSearch)
            };
            let around = stops.iter().cycle().skip(index + 1).take(stops.len() - 1);
            let next = around.clone().find(is_stop);
            let previous = around.filter(is_stop).last();
            for (forward, expected) in [(true, next), (false, previous)] {
                workspace.leave_native_control(*control, forward, &context);
                let reached = settle(&mut workspace);
                assert_eq!(
                    Some(&reached),
                    expected,
                    "{control:?} {forward} {navigation}"
                );
            }
        }
    }

    // A control that cannot take the keyboard is passed over.
    context.memory_mut(|memory| memory.request_focus(Pane::Archive.id()));
    frame(&mut workspace, vec![]);
    let tab = archive_key(egui::Key::Tab, egui::Modifiers::NONE);
    frame(&mut workspace, tab);
    frame(&mut workspace, vec![]);
    workspace.enter_native_control(&context, |control| {
        assert_eq!(control, ArchivePath);
        false
    });
    assert_eq!(settle(&mut workspace), Ok(FilesSearch));

    // The same backward, when Shift is up before the control is asked.
    context.memory_mut(|memory| memory.request_focus(Pane::Files.id()));
    frame(&mut workspace, vec![]);
    let back = archive_key(egui::Key::Tab, egui::Modifiers::SHIFT);
    for _ in 0..2 {
        frame(&mut workspace, back.clone());
        frame(&mut workspace, vec![]);
    }
    workspace.enter_native_control(&context, |control| {
        assert_eq!(control, FilesRefresh);
        false
    });
    assert_eq!(settle(&mut workspace), Ok(FilesSearch));

    // From a control that is no longer in the window, Tab goes to the list.
    workspace.leave_native_control(NativeControl::OpenArchive, true, &context);
    assert_eq!(settle(&mut workspace), drawn("Archive list"));
}

/// Tab goes from the toolbar's overflow button to the archive list, and
/// Shift-Tab goes back while the keyboard is still on the list (#781).
#[cfg(target_os = "macos")]
#[test]
fn shift_tab_returns_from_the_list_to_the_overflow_button() {
    use super::pane_focus::Pane;
    use NativeControl::{ArchivePath, ToolbarOverflow};

    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_three_panes(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_keyboard_navigation(true);
    let size = egui::vec2(1100.0, 700.0);
    let frame = |workspace: &mut ArchiveWorkspace, events| {
        native_workspace_frame(&context, workspace, size, 1, events);
    };
    // The AppKit control that has the keyboard after `events`, if any.
    let press = |workspace: &mut ArchiveWorkspace, events, takes_it: bool| {
        let mut native = None;
        for events in [events, vec![], vec![], vec![]] {
            frame(workspace, events);
            workspace.enter_native_control(&context, |control| {
                native = Some(control);
                takes_it
            });
        }
        native
    };
    let on_the_list = || context.memory(|memory| memory.has_focus(Pane::Archive.id()));
    let tab = |modifiers| archive_key(egui::Key::Tab, modifiers);
    let back = || tab(egui::Modifiers::SHIFT);
    for _ in 0..3 {
        frame(&mut workspace, vec![]);
    }
    context.memory_mut(|memory| memory.request_focus(Pane::Archive.id()));
    press(&mut workspace, vec![], true);

    // The stop before the list when the keyboard did not come from the button.
    assert_eq!(press(&mut workspace, back(), true), None);
    let before_the_list = context.memory(|memory| memory.focused());
    assert!(before_the_list.is_some() && !on_the_list());

    // Twice: the way back does not depend on where the focus was before.
    for _ in 0..2 {
        workspace.leave_native_control(ToolbarOverflow, true, &context);
        assert_eq!(press(&mut workspace, vec![], true), None);
        assert!(on_the_list());
        // The keyboard stays on the list while it moves in it.
        let down = archive_key(egui::Key::ArrowDown, egui::Modifiers::NONE);
        press(&mut workspace, down, true);
        assert!(on_the_list());
        assert_eq!(press(&mut workspace, back(), true), Some(ToolbarOverflow));
        assert!(!on_the_list());
    }

    // When the button is gone, Shift-Tab goes on to the stop before the list.
    workspace.leave_native_control(ToolbarOverflow, true, &context);
    press(&mut workspace, vec![], true);
    assert_eq!(press(&mut workspace, back(), false), Some(ToolbarOverflow));
    assert_eq!(context.memory(|memory| memory.focused()), before_the_list);

    // After the keyboard has left the list, or has come to it from the search
    // field, Shift-Tab does not lead to the toolbar.
    for through_the_path in [true, false] {
        workspace.leave_native_control(ToolbarOverflow, true, &context);
        press(&mut workspace, vec![], true);
        if through_the_path {
            let next = press(&mut workspace, tab(egui::Modifiers::NONE), true);
            assert_eq!(next, Some(ArchivePath));
            workspace.leave_native_control(ArchivePath, false, &context);
        } else {
            workspace.leave_search(&context);
        }
        press(&mut workspace, vec![], true);
        assert!(on_the_list());
        assert_eq!(press(&mut workspace, back(), true), None);
        assert_eq!(context.memory(|memory| memory.focused()), before_the_list);
    }

    // Without "Keyboard navigation" the button is not a stop.
    workspace.set_native_keyboard_navigation(false);
    workspace.leave_native_control(ToolbarOverflow, true, &context);
    press(&mut workspace, vec![], true);
    assert!(on_the_list());
    assert_eq!(press(&mut workspace, back(), true), None);
    assert_eq!(context.memory(|memory| memory.focused()), before_the_list);
}

/// The window can lose the keyboard just after Tab. No control takes it then,
/// and the workspace must not ask them in turn until the window has it again.
#[cfg(target_os = "macos")]
#[test]
fn tab_asks_each_appkit_control_only_once() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        show_sidebar: false,
        show_inspector: false,
        ..Default::default()
    };
    workspace.set_native_toolbar_attached(true);
    let size = egui::vec2(1100.0, 700.0);
    for _ in 0..3 {
        native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    }
    for modifiers in [egui::Modifiers::NONE, egui::Modifiers::SHIFT] {
        let mut asked = Vec::new();
        let mut events = archive_key(egui::Key::Tab, modifiers);
        for _ in 0..20 {
            let events = std::mem::take(&mut events);
            native_workspace_frame(&context, &mut workspace, size, 1, events);
            workspace.enter_native_control(&context, |control| {
                asked.push(control);
                false
            });
        }
        assert!(!asked.is_empty());
        let once = asked.iter().map(|control| *control as u8);
        assert_eq!(
            asked.len(),
            once.collect::<BTreeSet<_>>().len(),
            "{asked:?}"
        );
    }
}

/// The VoiceOver cursor goes into named groups only, so each row and control
/// has to be in one (#717).
#[cfg(target_os = "macos")]
#[test]
fn the_three_panes_are_named_groups_around_their_contents() {
    use egui::accesskit::{Node, NodeId, Role};

    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = workspace_with_three_panes(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let size = egui::vec2(1100.0, 700.0);
    for frame in 0..3 {
        native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
    }
    let output = native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    let update = output.platform_output.accesskit_update.unwrap();
    let nodes: std::collections::HashMap<NodeId, &Node> =
        update.nodes.iter().map(|(id, node)| (*id, node)).collect();
    fn walk(
        id: NodeId,
        group: &str,
        nodes: &std::collections::HashMap<NodeId, &Node>,
        found: &mut Vec<(String, Role, String)>,
    ) {
        let node = nodes[&id];
        let name = node.label().unwrap_or_default().to_owned();
        let group = if node.role() == Role::Pane && !name.is_empty() {
            name.clone()
        } else {
            group.to_owned()
        };
        if !matches!(node.role(), Role::GenericContainer | Role::TextRun) && !node.is_hidden() {
            found.push((group.clone(), node.role(), name));
        }
        for child in node.children() {
            walk(*child, &group, nodes, found);
        }
    }
    let mut found = Vec::new();
    walk(
        egui::accesskit_root_id().accesskit_id(),
        "",
        &nodes,
        &mut found,
    );
    let group_of = |name: &str| {
        let element = found.iter().find(|(_, _, label)| label == name);
        element.map(|(group, _, _)| group.as_str())
    };
    assert_eq!(group_of("Desktop"), Some("Files sidebar"));
    assert_eq!(group_of("Pin Folder to Sidebar"), Some("Files sidebar"));
    assert_eq!(group_of("second.txt"), Some("Archive"));
    assert_eq!(group_of("fixture.zip"), Some("Archive"));
    assert_eq!(group_of("Filename and archive metadata"), Some("Inspector"));
    // The adapter reports an empty frame for an element without bounds, and
    // each group has to lie around its contents.
    let bounds = |name: &str| {
        let mut named = nodes.values().filter(|node| node.label() == Some(name));
        let node = named.next().unwrap_or_else(|| panic!("{name}"));
        node.bounds()
            .unwrap_or_else(|| panic!("{name} has no bounds"))
    };
    for (group, inside) in [
        ("Files sidebar", "Desktop"),
        ("Files sidebar", "Pin Folder to Sidebar"),
        ("Archive", "second.txt"),
        ("Inspector", "Filename and archive metadata"),
    ] {
        let (group, inside) = (bounds(group), bounds(inside));
        // A row can be wider than the pane, which scrolls.
        let (x, y) = (inside.x0 + 1.0, (inside.y0 + inside.y1) / 2.0);
        assert!(
            (group.x0..group.x1).contains(&x) && (group.y0..group.y1).contains(&y),
            "{inside:?} starts outside {group:?}"
        );
    }
}

#[test]
fn the_arrow_keys_stay_in_the_menu_bar_while_a_heading_has_the_focus() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_three_panes(&fixture, &context);
    // On macOS the window draws the menu bar only without its AppKit shell.
    #[cfg(target_os = "macos")]
    workspace.report_native_shell_failure("no shell in this test", 0.0);
    let size = egui::vec2(1100.0, 700.0);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let headings = workspace.menu_headings.clone();
    assert!(headings.len() > 3);
    let focused = || context.memory(|memory| memory.focused());
    context.memory_mut(|memory| memory.request_focus(headings[0]));
    native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    assert_eq!(focused(), Some(headings[0]));
    let key = |key| archive_key(key, egui::Modifiers::NONE);
    for (frame, arrow, heading) in [
        (3, egui::Key::ArrowRight, headings[1]),
        (5, egui::Key::ArrowLeft, headings[0]),
        (7, egui::Key::ArrowRight, headings[1]),
    ] {
        native_workspace_frame(&context, &mut workspace, size, frame, key(arrow));
        native_workspace_frame(&context, &mut workspace, size, frame + 1, vec![]);
        assert_eq!(focused(), Some(heading), "{arrow:?}");
    }
    native_workspace_frame(&context, &mut workspace, size, 9, key(egui::Key::ArrowDown));
    assert!(workspace.row_selected(&RowKey::Entry(0)));
}

#[test]
fn the_files_tree_moves_with_the_keyboard_and_lists_a_folder_only_when_opened() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_sidebar = true;
    workspace.filesystem =
        Some(FilesystemBrowser::without_platform_places(context.clone()).unwrap());
    let home = fixture.path.parent().unwrap();
    let (first, second) = (home.join("First"), home.join("Second"));
    fs::create_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    let places = [(&first, "First"), (&second, "Second")].map(|(path, label)| FavoritePlace {
        path: path.clone(),
        label: label.into(),
    });
    workspace
        .filesystem
        .as_mut()
        .unwrap()
        .set_custom_places(&places)
        .unwrap();
    let size = egui::vec2(1100.0, 700.0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while workspace.favorites_rows.len() < 2
        || workspace.filesystem.as_ref().unwrap().roots_pending()
    {
        native_workspace_frame(&context, &mut workspace, size, 1, Vec::new());
        assert!(std::time::Instant::now() < deadline, "the places appear");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    context.memory_mut(|memory| memory.request_focus(super::pane_focus::Pane::Files.id()));
    native_workspace_frame(&context, &mut workspace, size, 2, Vec::new());
    let key = |key| {
        vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]
    };
    let active = |output: egui::FullOutput| {
        let update = output.platform_output.accesskit_update.unwrap();
        let pane = super::pane_focus::Pane::Files.id().accesskit_id();
        let node = |id| {
            update
                .nodes
                .iter()
                .find(|(node_id, _)| *node_id == id)
                .map(|(_, node)| node.clone())
        };
        assert_eq!(update.focus, pane, "the tree keeps the focus");
        node(node(pane)?.active_descendant()?)?
            .label()
            .map(str::to_owned)
    };

    native_workspace_frame(&context, &mut workspace, size, 3, key(egui::Key::ArrowDown));
    let output = native_workspace_frame(&context, &mut workspace, size, 4, Vec::new());
    assert_eq!(active(output).as_deref(), Some("Second"));
    assert_eq!(workspace.selected_place.as_ref(), Some(&second));
    let browser = workspace.filesystem.as_ref().unwrap();
    assert!(
        browser.listing(&second).is_none() && !browser.pending(&second),
        "moving onto a folder lists nothing (#671)"
    );

    for (time, pressed, expected) in [
        (5, egui::Key::ArrowUp, "First"),
        (7, egui::Key::End, "Second"),
        (9, egui::Key::Home, "First"),
        (11, egui::Key::ArrowLeft, "First"),
    ] {
        native_workspace_frame(&context, &mut workspace, size, time, key(pressed));
        let output = native_workspace_frame(&context, &mut workspace, size, time + 1, Vec::new());
        assert_eq!(active(output).as_deref(), Some(expected), "{pressed:?}");
    }
    assert_eq!(workspace.selected_place.as_ref(), Some(&first));
    assert!(workspace.expanded_places.is_empty());

    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        13,
        key(egui::Key::ArrowRight),
    );
    assert!(
        workspace.expanded_places.contains(&first),
        "Right opens the folder, which lists it"
    );
}

#[test]
fn a_keyboard_selected_row_takes_accessibility_focus() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"first.txt", b"one"), (b"second.txt", b"two")]),
    )
    .unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    let size = egui::vec2(1100.0, 700.0);
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    // The name of the node a screen reader treats as focused.
    let focused_name = |workspace: &mut ArchiveWorkspace, frame, events| {
        let output = native_workspace_frame(&context, workspace, size, frame, events);
        let update = output.platform_output.accesskit_update.unwrap();
        let node = |id| {
            update
                .nodes
                .iter()
                .find(|(node_id, _)| *node_id == id)
                .map(|(_, node)| node)
                .expect("the node is in the update")
        };
        let focus = node(update.focus);
        let focus = focus.active_descendant().map_or(focus, node);
        (focus.role(), focus.label().unwrap_or_default().to_owned())
    };
    focused_name(&mut workspace, 1, Vec::new());
    let after = |workspace: &mut ArchiveWorkspace, frame, event| {
        focused_name(workspace, frame, vec![event]);
        focused_name(workspace, frame + 1, Vec::new())
    };
    let (role, name) = after(&mut workspace, 2, key(egui::Key::ArrowDown));
    assert_eq!(
        role,
        super::archive_list_roles(workspace.view_mode == ViewMode::Outline).1
    );
    assert!(name.starts_with("first.txt"), "{name}");
    let (_, name) = after(&mut workspace, 4, key(egui::Key::ArrowDown));
    assert!(name.starts_with("second.txt"), "{name}");
    let (_, name) = after(&mut workspace, 6, key(egui::Key::ArrowUp));
    assert!(name.starts_with("first.txt"), "{name}");

    workspace.show_search = true;
    focused_name(&mut workspace, 8, Vec::new());
    context.memory_mut(|memory| memory.request_focus(egui::Id::unique("archive_search")));
    // The field locks the arrow keys once it has drawn with focus.
    focused_name(&mut workspace, 9, Vec::new());
    let (role, name) = after(&mut workspace, 10, key(egui::Key::ArrowDown));
    assert_eq!(
        (role, name.as_str()),
        (egui::accesskit::Role::TextInput, "Search archive"),
        "a text field keeps focus"
    );
}

#[test]
fn archive_menu_offers_conversion_only_with_a_clean_document() {
    let offered = |workspace: &ArchiveWorkspace| {
        let menus = workspace.desktop_menus();
        let entries = menus
            .iter()
            .find_map(|menu| match menu {
                MenuEntry::Submenu { title, entries, .. } if title == "Archive" => Some(entries),
                _ => None,
            })
            .expect("Archive menu");
        entries.iter().find_map(|entry| match entry {
            MenuEntry::Item { title, enabled, .. }
                if title.eq_ignore_ascii_case("Convert Archive…") =>
            {
                Some(*enabled)
            }
            _ => None,
        })
    };
    let fixture = Fixture::new(b"note.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    assert_eq!(offered(&workspace), Some(false));
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    assert_eq!(offered(&workspace), Some(true));
    workspace.select_row(0, egui::Modifiers::NONE);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);
    assert!(workspace.has_staged_edits());
    assert_eq!(offered(&workspace), Some(false));
}

#[cfg(target_os = "macos")]
#[test]
fn mac_conversion_checks_dos_times_and_privileged_modes_separately() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut local = stored_zip(b"note.txt", b"Note");
    let central = local.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    // A real DOS date, with no UTC timestamp.
    for offset in [12, central + 14] {
        local[offset..offset + 2].copy_from_slice(&0x5c21_u16.to_le_bytes());
    }
    let private = stored_zip_records(&[(b"run", b"Note", 0)], Some((1_760_000_000, 0o104755)));
    for (bytes, required) in [
        (
            local,
            "Discard local modification times without a time zone",
        ),
        (private, "Remove special permission bits"),
    ] {
        fs::write(&fixture.path, &bytes).unwrap();
        let mut workspace = opened_workspace(&fixture, &context);
        let output = fixture.directory.join("review.tar");
        workspace.set_native_alerts(Box::new(|_, _| {
            panic!("A loss received a generic confirmation")
        }));
        workspace.set_native_conversion_review(Box::new(move |alert, _, labels| {
            assert!(labels.contains(&required), "{labels:?}");
            assert_eq!(alert.default_action(), None);
            Box::pin(std::future::ready(lifecycle::NativeAlertAnswer::Cancel))
        }));
        workspace.conversion_destination_picked(Some(output.clone()), None, &context);
        finish_job(&mut workspace);
        assert!(workspace.conversion.reviewing(), "{:?}", workspace.error);
        workspace.service_conversion_review(&NoNativeParent, &context);
        assert!(!workspace.conversion.reviewing());
        assert!(!output.exists());
        assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn mac_conversion_lists_the_last_omitted_link_before_writing() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let names: Vec<_> = (0..501).map(|i| format!("link-{i:03}")).collect();
    let mut rows: Vec<_> = names
        .iter()
        .map(|name| (name.as_bytes(), b"note".as_slice(), 0))
        .collect();
    rows.push((b"note", b"kept", 0));
    let mut bytes = stored_zip_records(&rows, Some((1_760_000_000, 0o120777)));
    let last = bytes.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
    bytes[last + 40..last + 42].copy_from_slice(&0o100644_u16.to_le_bytes());
    fs::write(&fixture.path, &bytes).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    let output = fixture.directory.join("kept.7z");
    let shown = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = Arc::clone(&shown);
    workspace.set_native_conversion_review(Box::new(move |alert, _, labels| {
        assert!(labels.contains(&"Leave out the listed links"), "{labels:?}");
        record.lock().unwrap().push(alert);
        Box::pin(std::future::pending())
    }));
    let record = Arc::clone(&shown);
    workspace.set_native_input_review(Box::new(move |alert, _| {
        record.lock().unwrap().push(alert);
        Box::pin(std::future::pending())
    }));
    workspace.conversion_destination_picked(Some(output.clone()), None, &context);
    finish_job(&mut workspace);
    assert!(workspace.conversion.reviewing(), "{:?}", workspace.error);
    workspace.service_conversion_review(&NoNativeParent, &context);
    let summary = shown.lock().unwrap().pop().unwrap();
    let omissions = summary
        .actions
        .iter()
        .position(|a| a.label == "Review Omissions…")
        .expect("All 501 must be inspectable");
    let mut action = omissions;
    let mut listed = Vec::new();
    for _ in 0..10 {
        workspace.answer_conversion_review(lifecycle::NativeAlertAnswer::Action(action), &context);
        workspace.service_conversion_review(&NoNativeParent, &context);
        let page = shown.lock().unwrap().pop().unwrap();
        assert_eq!(page.actions[0].label, "Back to Review");
        let text = page.details.unwrap();
        listed.extend(
            text.lines()
                .filter_map(|line| line.split_once(": ").map(|(name, _)| name.to_owned())),
        );
        if page.actions.len() == 1 {
            break;
        }
        action = 1;
    }
    assert_eq!(listed, names);
    workspace.answer_conversion_review(lifecycle::NativeAlertAnswer::Action(0), &context);
    workspace.service_conversion_review(&NoNativeParent, &context);
    assert_eq!(
        shown.lock().unwrap().pop().unwrap().question,
        summary.question
    );
    workspace.answer_conversion_review(lifecycle::NativeAlertAnswer::Cancel, &context);
    assert!(!output.exists());
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_conversion_does_not_publish_when_decoding_discovers_another_omission() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut bytes = stored_zip_records(
        &[(b"broken-link", &[0xff], 0), (b"note", b"kept", 0)],
        Some((1_760_000_000, 0o120777)),
    );
    let last = bytes.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
    bytes[last + 40..last + 42].copy_from_slice(&0o100644_u16.to_le_bytes());
    fs::write(&fixture.path, &bytes).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    let output = fixture.directory.join("notes.tar");
    let shown = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = Arc::clone(&shown);
    workspace.set_native_conversion_review(Box::new(move |alert, _, labels| {
        record.lock().unwrap().push((
            alert,
            labels.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        ));
        Box::pin(std::future::ready(lifecycle::NativeAlertAnswer::Action(0)))
    }));
    workspace.conversion_destination_picked(Some(output.clone()), None, &context);
    finish_job(&mut workspace);
    workspace.service_conversion_review(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert!(
        !output.exists(),
        "The initial review promised to keep this link"
    );
    assert!(workspace.conversion.reviewing(), "{:?}", workspace.error);
    workspace.service_conversion_review(&NoNativeParent, &context);
    let shown = shown.lock().unwrap();
    assert_eq!(shown.len(), 2);
    let (review, labels) = &shown[1];
    assert!(
        labels
            .iter()
            .any(|label| label == "Leave out the listed links")
    );
    assert!(
        review.detail.contains("broken-link") && review.detail.contains("not UTF-8"),
        "{}",
        review.detail
    );
    assert!(!review.detail.contains("Keep symbolic links as links"));
    assert!(review.detail.contains("1 entry ·"), "{}", review.detail);
    finish_job(&mut workspace);
    assert!(output.exists(), "{:?}", workspace.error);
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
}

#[cfg(target_os = "macos")]
#[test]
fn conversion_cannot_consent_to_plaintext_with_an_ordinary_alert() {
    let fixture = Fixture::new(b"unused.txt");
    let original = archive_passwords::corpus::corpus("7zip-aes256.zip");
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.set_native_alerts(Box::new(|_, _| {
        panic!("A generic OK cannot authorize plaintext")
    }));
    let output = fixture.directory.join("exposed.tar");
    workspace.conversion_destination_picked(Some(output.clone()), None, &context);
    finish_job(&mut workspace);
    assert!(workspace.conversion.reviewing());
    workspace.service_conversion_review(&NoNativeParent, &context);
    assert!(!workspace.conversion.reviewing());
    assert!(
        workspace
            .error
            .as_deref()
            .is_some_and(|s| s.contains("approval"))
    );
    assert!(!output.exists());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn conversion_reviews_entries_and_comment_loss_before_writing_a_new_archive() {
    let fixture = Fixture::new(b"note.txt");
    let mut original = fs::read(&fixture.path).unwrap();
    let comment = b"This is the archive's comment.";
    let length_field = original.len() - 2;
    original[length_field..].copy_from_slice(&(comment.len() as u16).to_le_bytes());
    original.extend(comment);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.select_row(0, egui::Modifiers::NONE);
    let shown = Arc::new(std::sync::Mutex::new(Vec::<lifecycle::NativeAlert>::new()));
    let record = Arc::clone(&shown);
    workspace.set_native_alerts(Box::new(move |alert, _| {
        record.lock().unwrap().push(alert);
        Box::pin(std::future::pending())
    }));

    let destination = fixture.directory.join("reviewed.tar");
    #[cfg(target_os = "macos")]
    {
        let record = Arc::clone(&shown);
        workspace.set_native_conversion_review(Box::new(move |alert, _, approvals| {
            assert_eq!(approvals, ["Omit archive and file comments"]);
            assert_eq!(alert.default_action(), None);
            record.lock().unwrap().push(alert);
            Box::pin(std::future::pending())
        }));
    }
    let choose = |workspace: &mut ArchiveWorkspace| {
        workspace.dispatch_command(WorkspaceCommand::ConvertArchive, &context);
        let (mut picker, answer) = controlled_picker(workspace.generation, &context);
        picker.purpose = workspace
            .native_picker_request
            .take()
            .expect("conversion Save panel");
        assert_eq!(picker.purpose, NativePickerPurpose::ConvertArchive);
        workspace.native_picker = Some(picker);
        answer.send(Some(destination.clone())).unwrap();
        workspace.poll_native_picker(&context);
        finish_job(workspace);
        workspace.service_conversion_review(&NoNativeParent, &context);
    };
    choose(&mut workspace);
    assert!(!destination.exists());
    {
        let alerts = shown.lock().unwrap();
        let review = alerts.last().unwrap();
        assert!(review.loses_data);
        assert!(review.detail.contains("Omit archive and entry comments."));
        assert!(review.detail.contains("TAR Archive (PAX)"));
        assert_eq!(
            review.actions[1].label,
            new_archive::platform_case("Review Entries…")
        );
    }
    workspace.answer_conversion_review(lifecycle::NativeAlertAnswer::Action(1), &context);
    workspace.service_conversion_review(&NoNativeParent, &context);
    {
        let alerts = shown.lock().unwrap();
        let entries = alerts.last().unwrap();
        assert_eq!(entries.question, "Entries in the new archive");
        assert!(entries.detail.contains("[0]  note.txt"));
        assert_eq!(
            entries.actions[0].label,
            new_archive::platform_case("Back to Review")
        );
    }
    workspace.answer_conversion_review(lifecycle::NativeAlertAnswer::Cancel, &context);
    assert!(!destination.exists());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);

    choose(&mut workspace);
    workspace.answer_conversion_review(lifecycle::NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert!(destination.exists(), "{:?}", workspace.error);
    assert!(workspace.status.contains("reviewed.tar"));
    assert_eq!(workspace.selected, Some(0));
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        fixture.path
    );
    let opened = open_archive(
        &destination,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(opened.entries[0].name.display, "note.txt");
    let mut decoded = Vec::new();
    let cancel = CancellationToken::new();
    let mut stream = arcforge_core::archive::begin_stream(
        &opened,
        &arcforge_core::archive::StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    stream.copy_entry(0, &mut decoded, &mut |_| {}).unwrap();
    stream.finish().unwrap();
    assert_eq!(decoded, b"Fixture preview\n");
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn conversion_releases_workspace_when_its_worker_disconnects() {
    let fixture = Fixture::new(b"note.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let (worker, requests, replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    workspace.conversion_destination_picked(
        Some(fixture.directory.join("new.tar")),
        None,
        &context,
    );
    assert!(matches!(
        requests.try_recv().unwrap().task,
        Task::ReviewConversion(_)
    ));
    drop(replies);

    workspace.poll();

    assert!(workspace.conversion.running.is_none());
    assert!(workspace.toolbar_state().can_convert_archive);
    assert!(workspace.status.contains("review stopped"));
}

#[test]
fn conversion_confirmation_cannot_write_into_a_replacement_directory() {
    let fixture = Fixture::new(b"note.txt");
    let parent = fixture.directory.join("chosen");
    let moved = fixture.directory.join("moved");
    fs::create_dir(&parent).unwrap();
    let destination = parent.join("new.tar");
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.conversion_destination_picked(Some(destination.clone()), None, &context);
    finish_job(&mut workspace);
    assert!(workspace.conversion.reviewing());
    let replaced = match fs::rename(&parent, &moved) {
        Ok(()) => {
            fs::create_dir(&parent).unwrap();
            true
        }
        // On Windows cap-std holds directories without FILE_SHARE_DELETE.
        Err(error) if cfg!(windows) && error.raw_os_error() == Some(32) => false,
        Err(error) => panic!("could not move the reviewed directory: {error}"),
    };
    assert!(!destination.exists());

    workspace.answer_conversion_review(lifecycle::NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);

    assert!(!moved.join("new.tar").exists());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    if replaced {
        assert!(!destination.exists());
        assert_eq!(
            workspace.error.as_deref(),
            Some(super::native_path::archive_error(&ArchiveError::DestinationChanged).as_str()),
        );
    } else {
        assert!(destination.is_file(), "{:?}", workspace.error);
        assert!(workspace.error.is_none());
        // Confirmation finished and the capability no longer pins the directory.
        fs::rename(&parent, &moved).unwrap();
        assert!(moved.join("new.tar").is_file());
    }
}

#[cfg(feature = "native-capture")]
#[test]
fn conversion_resumes_with_the_approved_decoder_memory() {
    use arcforge_core::archive::memory::capture_memory;

    let _memory = hold_capture_memory();
    let fixture = Fixture::new(b"unused.txt");
    let path = long_window(&fixture);
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(lifecycle::NativeAlertAnswer::Action(0)))
    }));
    capture_memory::set(Some(64 << 30));
    workspace.open(path, &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    let destination = fixture.directory.join("converted.tar");
    workspace.conversion_destination_picked(Some(destination.clone()), None, &context);
    finish_job(&mut workspace);
    assert!(workspace.conversion.reviewing());

    capture_memory::set(Some(64 << 20));
    workspace.answer_conversion_review(lifecycle::NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    let asked = workspace.memory_prompt_on_screen();
    let unpublished = !destination.exists();
    workspace.service_memory_prompt(&NoNativeParent, &context);
    finish_job(&mut workspace);
    capture_memory::set(None);

    assert!(asked);
    assert!(unpublished);
    assert!(destination.exists(), "{:?}", workspace.error);
    assert!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .agreed_memory()
            .is_some()
    );
}

/// Every text a frame painted, for checking what a view shows.
fn painted_texts(output: &egui::FullOutput) -> Vec<String> {
    fn collect(shape: &egui::epaint::Shape, texts: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(text) => texts.push(text.galley.job.text.clone()),
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, texts);
                }
            }
            _ => {}
        }
    }
    let mut texts = Vec::new();
    for shape in &output.shapes {
        collect(&shape.shape, &mut texts);
    }
    texts
}

const README: &[u8] = b"# Title\n\nSome **bold** text <script>alert(1)</script>.\n\n\
<img src=\"https://example.com/pixel.gif\" onerror=\"alert(2)\">\n\n[docs](https://example.com/docs)\n";

#[test]
fn a_markdown_entry_opens_rendered_and_switches_to_its_text() {
    let fixture = Fixture::new(b"readme.md");
    fs::write(&fixture.path, stored_zip(b"readme.md", README)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_inspector = false;
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let preview = workspace.preview.as_ref().expect("the preview loaded");
    let document = Arc::clone(preview.formatted.as_ref().expect("a Rendered view"));
    assert_eq!(
        document.plain_text(),
        "Title\nSome bold text .\n[Image]\ndocs"
    );
    assert!(
        workspace.preview_show_image,
        "the Rendered view comes first"
    );

    workspace.open_preview_window(&context);
    configure_style(&context);
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let texts = painted_texts(&output);
    for shown in [
        "Rendered",
        "Text (UTF-8)",
        "Hex",
        "Title",
        "Some bold text .",
        "docs",
    ] {
        assert!(
            texts.iter().any(|text| text == shown),
            "{shown} in {texts:?}"
        );
    }
    assert!(
        !texts
            .iter()
            .any(|text| text.contains("alert") || text.contains("# Title")),
        "{texts:?}"
    );

    workspace.dispatch_command(WorkspaceCommand::SelectAllPreview, &context);
    workspace.dispatch_command(WorkspaceCommand::CopyPreview, &context);
    let output = native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    assert!(
        output
            .platform_output
            .commands
            .contains(&egui::OutputCommand::CopyText(document.plain_text())),
        "Copy takes the rendered text"
    );

    let (text_tab, _) = painted_text_rect(&output, "Text (UTF-8)").unwrap();
    click_workspace(
        &context,
        &mut workspace,
        size,
        text_tab.center(),
        egui::PointerButton::Primary,
        4,
    );
    assert!(!workspace.preview_show_image && !workspace.preview_hex);
    let output = native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
    let texts = painted_texts(&output);
    assert!(texts.iter().any(|text| text == "# Title"), "{texts:?}");

    let (rendered_tab, _) = painted_text_rect(&output, "Rendered").unwrap();
    click_workspace(
        &context,
        &mut workspace,
        size,
        rendered_tab.center(),
        egui::PointerButton::Primary,
        7,
    );
    assert!(workspace.preview_show_image);
}

#[test]
fn the_inspector_shows_an_html_entry_rendered_with_a_text_choice() {
    let fixture = Fixture::new(b"page.html");
    fs::write(
        &fixture.path,
        stored_zip(
            b"page.html",
            b"<html><body onload=\"steal()\"><h2>Report</h2><p>Line <b>one</b></p>\
              <script>document.write('injected')</script></body></html>",
        ),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    configure_style(&context);
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    let texts = painted_texts(&output);
    for shown in ["Rendered", "Text (UTF-8)", "Report", "Line one"] {
        assert!(
            texts.iter().any(|text| text == shown),
            "{shown} in {texts:?}"
        );
    }
    assert!(
        !texts
            .iter()
            .any(|text| text.contains("injected") || text.contains("steal")),
        "{texts:?}"
    );
}

#[test]
fn only_utf8_html_and_markdown_entries_have_a_rendered_view() {
    let prepare = |name: &str, bytes: &[u8]| {
        PreparedPreview::new(
            EntryPreviewPayload {
                entry_id: 0,
                bytes: Arc::new(bytes.to_vec()),
                crc32_verified: true,
            },
            Some(name),
            None,
            &CancellationToken::new(),
        )
        .unwrap()
    };
    assert!(prepare("notes.txt", b"# Not markdown").formatted.is_none());
    assert!(prepare("page.html", b"<p>caf\xe9</p>").formatted.is_none());
    let with_mark = prepare("page.htm", b"\xef\xbb\xbf<p>Text</p>");
    assert_eq!(with_mark.formatted.unwrap().plain_text(), "Text");
    let canceled = CancellationToken::new();
    canceled.cancel();
    assert!(
        PreparedPreview::new(
            EntryPreviewPayload {
                entry_id: 0,
                bytes: Arc::new(b"<p>x</p>".repeat(8192)),
                crc32_verified: true,
            },
            Some("big.html"),
            None,
            &canceled,
        )
        .is_err()
    );
}

#[test]
fn windows_review_opens_beside_the_list_without_a_picker_or_a_write() {
    let fixture = Fixture::new(b"Illustrations/Lake.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    workspace.set_native_extraction_form_attached(true);
    workspace.dispatch_command(WorkspaceCommand::ExtractAll, &context);
    assert!(!workspace.native_picker_pending(), "Browse is optional");
    assert!(workspace.extraction.open);
    assert!(workspace.native_extraction_form().is_none());
    assert_eq!(workspace.extraction.parent(), fixture.directory);
    assert!(!workspace.extraction_active());
    workspace.close_extraction_sheet();
    assert_eq!(fs::read_dir(&fixture.directory).unwrap().count(), 1);
}
