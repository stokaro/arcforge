//! Scenes 70 to 78 reach their ready state with the real RAR fixtures, so a
//! native capture run only has to add the pixels.

use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::task::Poll;

use arcforge_core::archive::rar::{RAR_CREATE_POLICY, SOLID_RAR4_WARNING};

use super::open_failure::{Apps, Shown};
use super::*;
use crate::native_capture::{ReadyScene, Scene};
use crate::open_failure::FailureAction;

/// An alert that stays open until the test answers it, as a native one does.
struct Pending(Arc<Mutex<Option<NativeAlertAnswer>>>);

impl Future for Pending {
    type Output = NativeAlertAnswer;

    fn poll(self: Pin<&mut Self>, _: &mut std::task::Context<'_>) -> Poll<NativeAlertAnswer> {
        self.0
            .lock()
            .unwrap()
            .take()
            .map_or(Poll::Pending, Poll::Ready)
    }
}

fn hex_bytes(text: &str) -> Vec<u8> {
    let hex: String = text.split_whitespace().collect();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

#[test]
fn rar_capture_scenes_reach_their_ready_state_with_the_real_fixtures() {
    let fixture = Fixture::new(b"unused.txt");
    let directory = &fixture.directory;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::write(
        directory.join("Field Notes.rar"),
        hex_bytes(include_str!(
            "../../../../tests/fixtures/rar-field-notes.hex"
        )),
    )
    .unwrap();
    fs::copy(
        root.join("vendor/rars/tests/fixtures/rar50/header_encrypted.rar"),
        directory.join("locked.rar"),
    )
    .unwrap();
    // The existing file scene 76's Save As would replace.
    let review_target = directory.join("Field Notes copy.rar");
    fs::copy(
        root.join("vendor/rars/tests/fixtures/rar50/multifile.rar"),
        &review_target,
    )
    .unwrap();
    let input = directory.join("Station Log");
    fs::create_dir(&input).unwrap();
    fs::write(input.join("readings.csv"), b"time,depth\n09:00,4.2\n").unwrap();
    fs::write(input.join("notes.txt"), b"Calm sea.\n").unwrap();
    let saved_copy = directory.join("workspace-demo-edited.zip");

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_desktop(Arc::new(Shown::default()));
    workspace.set_applications(Arc::new(Apps::default()));
    let answer = Arc::new(Mutex::new(None));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (slot, recorder) = (answer.clone(), asked.clone());
    workspace.set_native_alerts(Box::new(move |alert, _| {
        recorder.lock().unwrap().push(alert.question.clone());
        Box::pin(Pending(slot.clone()))
    }));

    let mut frame = 0;
    let mut ready = |workspace: &mut ArchiveWorkspace, scene: Scene| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            native_workspace_frame(
                &context,
                workspace,
                egui::vec2(1280.0, 800.0),
                frame,
                Vec::new(),
            );
            frame += 1;
            // The session's order: after the frame, before the native shell.
            // prepare_native_capture first waits for the Favorites sidebar,
            // which a test workspace does not have.
            let prepared = match scene {
                Scene::NewRarSolid | Scene::NewRarReview => {
                    workspace.prepare_new_rar_capture(scene, &context, &saved_copy)
                }
                Scene::RarStagedEdit
                | Scene::RarSaveReview
                | Scene::RarSaveCanceled
                | Scene::RarSavedCopy => {
                    workspace.prepare_rar_edit_capture(scene, &context, &saved_copy)
                }
                _ => workspace.prepare_rar_capture(scene, &context, &saved_copy),
            }
            .unwrap_or_else(|error| panic!("{}: {error}", scene.name()));
            if let Some(prepared) = prepared {
                return prepared;
            }
            workspace.capture_creation_destination(scene, true, &saved_copy, &context);
            workspace.service_native_picker(&NoNativeParent, &context);
            assert!(
                std::time::Instant::now() < deadline,
                "{} did not become ready",
                scene.name()
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };

    let ReadyScene::Rar(entry) = ready(&mut workspace, Scene::RarEntry) else {
        panic!("scene 70 must report the RAR record");
    };
    assert_eq!(entry.archive_name, "Field Notes.rar");
    assert_eq!(
        (entry.provider.as_str(), entry.format.as_str()),
        ("rars", "rar")
    );
    assert_eq!(entry.entries, 7);
    assert_eq!(
        entry.selected_entry.as_deref(),
        Some("Field Notes/Data/readings.csv")
    );
    assert_eq!(entry.entry_codec.as_deref(), Some("rar5"));
    assert_eq!(entry.entry_crc32.as_deref(), Some("e9e84636"));
    assert_eq!(entry.preview_bytes, Some(1629));
    assert_eq!((entry.inspector_tab, entry.inspector_visible), (0, true));
    assert_eq!(
        entry.entry_details,
        [
            "Method: Normal",
            "Dictionary: 1 MiB",
            "Solid: No",
            "Host OS: Unix"
        ]
    );
    assert!(!entry.dirty && entry.error.is_none());

    let ReadyScene::Rar(info) = ready(&mut workspace, Scene::RarInfo) else {
        panic!("scene 71 must report the RAR record");
    };
    assert_eq!(info.snapshot_id, entry.snapshot_id);
    assert_eq!(info.selected_entry, None);
    assert!(info.entry_details.is_empty());
    assert_eq!((info.inspector_tab, info.inspector_visible), (1, true));
    assert_eq!(
        info.format_details,
        [
            "Version: RAR 5",
            "Solid: Yes",
            "Recovery record: Yes",
            "Dictionary: 1 MiB"
        ]
    );
    assert_eq!(info.implementation.as_deref(), Some("Native Rust, bundled"));
    // Save edits this archive, so Info lists no operation as unavailable.
    assert!(info.reasons.is_empty(), "{:?}", info.reasons);

    let ReadyScene::NewArchive(solid) = ready(&mut workspace, Scene::NewRarSolid) else {
        panic!("scene 72 must report the New Archive record");
    };
    let alert = solid.alert.expect("scene 72 shows an alert");
    assert_eq!(alert.question, "Solid Compression");
    assert_eq!(alert.actions, ["Not Solid", "Solid"]);
    assert_eq!(alert.kind, "warning");
    assert!(
        alert.detail.contains(SOLID_RAR4_WARNING),
        "{}",
        alert.detail
    );
    assert_eq!(solid.archive_name, "Field Notes.rar");
    // Only the solid question reached the screen: the capture answered the
    // review and the format and level steps before they were presented.
    assert_eq!(*asked.lock().unwrap(), ["Solid Compression"]);
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Action(1));

    let ReadyScene::NewArchive(review) = ready(&mut workspace, Scene::NewRarReview) else {
        panic!("scene 73 must report the New Archive record");
    };
    let alert = review.alert.expect("scene 73 shows an alert");
    assert_eq!(alert.question, "Review New RAR Archive");
    assert_eq!(
        alert.actions,
        [
            "Choose Destination…",
            "Compression Options…",
            "Add More Inputs…"
        ]
    );
    assert_eq!(alert.kind, "warning");
    for text in [
        "RAR 4 · Normal · Solid · RAR archive",
        SOLID_RAR4_WARNING,
        RAR_CREATE_POLICY.summary,
        "3 entries",
        "Station Log/readings.csv",
    ] {
        assert!(alert.detail.contains(text), "{text}: {}", alert.detail);
    }
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);

    let ReadyScene::OpenFailure(failure) = ready(&mut workspace, Scene::EncryptedOpenFailure)
    else {
        panic!("scene 74 must report the open failure");
    };
    assert_eq!(failure.file_name, "locked.rar");
    assert_eq!(failure.question, "“locked.rar” is encrypted.");
    assert!(failure.detail.contains("(#49)"), "{}", failure.detail);
    assert!(failure.details);
    // An encrypted file can go to the usual application, or be shown in its
    // folder; a scan for local headers cannot read encrypted headers.
    assert_eq!(
        failure.actions,
        [
            FailureAction::OpenInDefaultApp.label(),
            FailureAction::Reveal.label()
        ]
    );
    assert_eq!(failure.status, failure.question);
    assert!(workspace.document.is_none());
    assert!(!directory.join("Station Log.rar").exists());
    assert_eq!(
        *asked.lock().unwrap(),
        [
            "Solid Compression",
            "Review New RAR Archive",
            "“locked.rar” is encrypted."
        ]
    );
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);

    let source = directory.join("Field Notes.rar");
    let source_bytes = fs::read(&source).unwrap();
    let target_bytes = fs::read(&review_target).unwrap();
    // Each folder has one row, which carries its directory record.
    let staged_rows = [
        "Field Notes/",
        "Field Notes/About.txt",
        "Field Notes/Data/",
        "Field Notes/Data/readings.csv",
        "Field Notes/Journal/",
        "Field Notes/Journal/2026-11-29.txt",
    ];
    let ReadyScene::RarEdit(staged) = ready(&mut workspace, Scene::RarStagedEdit) else {
        panic!("scene 75 must report the RAR edit record");
    };
    assert_eq!(staged.archive_name, "Field Notes.rar");
    assert_eq!(
        (staged.provider.as_str(), staged.format.as_str()),
        ("rars", "rar")
    );
    assert_eq!(staged.entries, 7);
    assert_eq!(staged.rows, staged_rows);
    assert_eq!(staged.marked_rows, ["Field Notes/About.txt · renamed"]);
    assert_eq!((staged.pending_deletions, staged.pending_renames), (1, 1));
    assert_eq!(
        staged.selected_entry.as_deref(),
        Some("Field Notes/About.txt")
    );
    assert_eq!(staged.preview_bytes, Some(368));
    assert_eq!((staged.inspector_tab, staged.inspector_visible), (0, true));
    assert!(staged.dirty && staged.error.is_none() && staged.alert.is_none());

    let ReadyScene::RarEdit(review) = ready(&mut workspace, Scene::RarSaveReview) else {
        panic!("scene 76 must report the RAR edit record");
    };
    let alert = review.alert.expect("scene 76 shows the save review");
    assert_eq!(alert.question, "Replace this file?");
    assert_eq!(alert.actions, ["Replace File"]);
    assert_eq!(alert.kind, "warning");
    assert!(
        alert.detail.contains("Field Notes copy.rar")
            && alert
                .detail
                .contains("This save replaces the existing file at this location."),
        "{}",
        alert.detail
    );
    assert_eq!(review.status, "Review the RAR metadata before saving.");
    assert_eq!(review.snapshot_id, staged.snapshot_id);
    assert_eq!(review.rows, staged_rows);
    assert_eq!((review.pending_deletions, review.pending_renames), (1, 1));
    assert_eq!(review.selected_entry, staged.selected_entry);
    assert_eq!(review.preview_bytes, Some(368));
    assert!(review.error.is_none());
    // The worker holds its verified stage beside the target while it waits.
    let stages = || {
        fs::read_dir(directory)
            .unwrap()
            .filter(|entry| {
                entry
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .as_encoded_bytes()
                    .starts_with(b".arcforge-save-")
            })
            .count()
    };
    assert_eq!(stages(), 1);
    assert_eq!(fs::read(&review_target).unwrap(), target_bytes);
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);

    let ReadyScene::RarEdit(canceled) = ready(&mut workspace, Scene::RarSaveCanceled) else {
        panic!("scene 77 must report the RAR edit record");
    };
    assert!(canceled.alert.is_none());
    assert_eq!(
        canceled.status,
        "Save cancelled. Your changes are still staged."
    );
    assert_eq!(canceled.snapshot_id, staged.snapshot_id);
    assert_eq!(canceled.rows, staged_rows);
    assert_eq!(
        (canceled.pending_deletions, canceled.pending_renames),
        (1, 1)
    );
    assert!(canceled.dirty && canceled.error.is_none());
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(fs::read(&review_target).unwrap(), target_bytes);
    assert_eq!(stages(), 0);

    let saved = directory.join("Field Notes edited.rar");
    assert!(!saved.exists());
    let ReadyScene::RarEdit(copy) = ready(&mut workspace, Scene::RarSavedCopy) else {
        panic!("scene 78 must report the RAR edit record");
    };
    assert_eq!(copy.archive_name, "Field Notes edited.rar");
    assert_ne!(copy.snapshot_id, staged.snapshot_id);
    assert_eq!(copy.entries, 6);
    assert_eq!(copy.rows, staged_rows);
    assert!(copy.marked_rows.is_empty(), "{:?}", copy.marked_rows);
    assert_eq!((copy.pending_deletions, copy.pending_renames), (0, 0));
    assert_eq!(
        copy.selected_entry.as_deref(),
        Some("Field Notes/About.txt")
    );
    assert_eq!(copy.preview_bytes, Some(368));
    assert_eq!(
        copy.saved_status.as_deref(),
        Some("Saved Field Notes edited.rar · 1 renamed or moved · 1 removed")
    );
    assert_eq!(
        copy.comment.as_deref(),
        Some("Field Notes: a sample made by RAR for ArcForge's screenshots.\n")
    );
    assert!(!copy.dirty && copy.error.is_none());
    assert_eq!(fs::read(&source).unwrap(), source_bytes);
    assert_eq!(fs::read(&review_target).unwrap(), target_bytes);
    assert_eq!(stages(), 0);
    let reopened = open_archive(
        &saved,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let mut names: Vec<_> = reopened
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "Field Notes",
            "Field Notes/About.txt",
            "Field Notes/Data",
            "Field Notes/Data/readings.csv",
            "Field Notes/Journal",
            "Field Notes/Journal/2026-11-29.txt",
        ]
    );
    // Only the review and the encrypted RAR asked questions after scene
    // 73; the new-file save asked none.
    assert_eq!(
        asked.lock().unwrap().last().map(String::as_str),
        Some("Replace this file?")
    );
}
