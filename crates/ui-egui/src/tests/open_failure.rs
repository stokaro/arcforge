//! A file that does not open says why and offers only what can work (#150).

use std::time::{Duration, Instant};

use super::*;
use crate::open_failure::{FailureAction, Pending};

#[cfg(feature = "native-capture")]
#[test]
fn compound_capture_reads_the_selected_member_and_only_offers_to_locate_media() {
    use crate::native_capture::{ReadyScene, Scene};
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    let folder = fixture.directory.join("Storage scene fixtures");
    fs::create_dir(&folder).unwrap();
    let saved = fixture.directory.join("saved.zip");
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    let mut frame = 0;
    for (scene, name, bytes, expected) in [
        (
            Scene::CompoundStream,
            "Notebook.cfb",
            include_bytes!("../../../../tests/fixtures/compound/storage-v3.cfb").as_slice(),
            Some("first\n"),
        ),
        (
            Scene::InstallerFile,
            "Field Notes.msi",
            include_bytes!("../../../../tests/fixtures/compound/embedded.msi").as_slice(),
            Some("The second file.\n"),
        ),
        (
            Scene::InstallerMedia,
            "Separate media.msi",
            include_bytes!("../../../../tests/fixtures/compound/external.msi").as_slice(),
            None,
        ),
        (
            Scene::ResourceBitmap,
            "Gallery.dll",
            include_bytes!("../../../../tests/fixtures/object-views/bitmap.bin").as_slice(),
            None,
        ),
        (
            Scene::NsisFile,
            "Paper Setup.exe",
            include_bytes!("../../../../tests/fixtures/nsis/solid-lzma.bin").as_slice(),
            Some("These are original test files.\n"),
        ),
        (
            Scene::InnoFile,
            "Journal Setup.exe",
            include_bytes!("../../../../tests/fixtures/inno/solid-zip.bin").as_slice(),
            Some("Original test material.\n"),
        ),
        (
            Scene::AppleArchiveFile,
            "Swatches.aar",
            include_bytes!("../../../../tests/fixtures/apple-archive/linked.aar").as_slice(),
            Some("Blue color\n"),
        ),
        (
            Scene::ApplePackageFile,
            "Swatches.pkg",
            include_bytes!("../../../../tests/fixtures/apple-archive/example.pkg").as_slice(),
            Some("Blue color\n"),
        ),
        (
            Scene::UefiSection,
            "Records.fv",
            include_bytes!("../../../../tests/fixtures/firmware/nested.fv").as_slice(),
            Some("One record.\n"),
        ),
        (
            Scene::HexAddressRange,
            "Addresses.hex",
            include_bytes!("../../../../tests/fixtures/firmware/sparse.ihex").as_slice(),
            Some("offset two\n"),
        ),
        (
            Scene::GptPartition,
            "Field disk.img",
            include_bytes!("../../../../tests/fixtures/disk/gpt-4096.img").as_slice(),
            None,
        ),
        (
            Scene::QcowNested,
            "Station.qcow2",
            include_bytes!("../../../../tests/fixtures/disk/qcow2-v3.img.gz").as_slice(),
            Some("Blue notes.\n"),
        ),
        (
            Scene::DmgNested,
            "Field Notes.dmg",
            include_bytes!("../../../../tests/fixtures/disk/udzo.dmg").as_slice(),
            Some("Blue notes.\n"),
        ),
        (
            Scene::ExfatFile,
            "Cards.exfat",
            include_bytes!("../../../../tests/fixtures/disk/exfat.img.gz").as_slice(),
            Some("A blue card.\n"),
        ),
        (
            Scene::NtfsFile,
            "Field notes.ntfs",
            include_bytes!("../../../../tests/fixtures/disk/ntfs.img.gz").as_slice(),
            Some("Blue notes.\n"),
        ),
        (
            Scene::ExtFile,
            "Archive.ext4",
            include_bytes!("../../../../tests/fixtures/disk/ext4-1024.img.gz").as_slice(),
            Some("Blue notes.\n"),
        ),
        (
            Scene::SquashFile,
            "Samples.sqfs",
            include_bytes!("../../../../tests/fixtures/disk/fragment.sqfs").as_slice(),
            Some("Blue notes.\n"),
        ),
        (
            Scene::CramFile,
            "Guides.cramfs",
            include_bytes!("../../../../tests/fixtures/disk/big.cramfs").as_slice(),
            Some("Read the field notes.\n"),
        ),
        (
            Scene::ApfsSnapshots,
            "Field Kit.dmg",
            include_bytes!("../../../../tests/fixtures/disk/apfs-snapshots.dmg").as_slice(),
            None,
        ),
        (
            Scene::MacBinHex,
            "Resume.hqx",
            include_bytes!("../../../../tests/fixtures/mac-files/binhex.hqx").as_slice(),
            None,
        ),
    ] {
        if matches!(
            scene,
            Scene::QcowNested | Scene::ExfatFile | Scene::NtfsFile | Scene::ExtFile
        ) {
            let mut output = fs::File::create(folder.join(name)).unwrap();
            std::io::copy(&mut flate2::read::GzDecoder::new(bytes), &mut output).unwrap();
        } else {
            fs::write(folder.join(name), bytes).unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            frame += 1;
            let output = native_workspace_frame(
                &context,
                &mut workspace,
                egui::vec2(1280.0, 800.0),
                frame,
                vec![],
            );
            finish_job(&mut workspace);
            if let Some(ready) = workspace
                .prepare_compound_capture(scene, &context, &saved)
                .unwrap()
            {
                let ReadyScene::Compound(view) = ready else {
                    panic!("unexpected scene {scene:?}")
                };
                assert_eq!(view.archive_name, name);
                let nested = matches!(scene, Scene::QcowNested | Scene::DmgNested);
                let snapshots = scene == Scene::ApfsSnapshots;
                assert_eq!(
                    workspace.levels.depth(),
                    if nested { 2 } else { usize::from(snapshots) }
                );
                assert_eq!(view.enclosing_entries.len(), workspace.levels.depth());
                if nested {
                    let outer = if scene == Scene::QcowNested {
                        "qcow2"
                    } else {
                        "dmg"
                    };
                    assert_eq!(view.enclosing_entries[0], [outer, "Logical disk.img"]);
                    assert_eq!(view.enclosing_entries[1], ["mbr", "Partition 1.img"]);
                    assert_eq!(view.format, "fat");
                    assert_eq!(workspace.levels.outer()[1].child.name, "Partition 1.img");
                }
                if snapshots {
                    assert_eq!(view.enclosing_entries[0], ["dmg", "Logical disk.img"]);
                    assert_eq!(view.format, "apfs-snapshots");
                    assert_eq!(view.inspector_tab, 1);
                    assert_eq!(view.selected_size, Some(16_777_216));
                }
                if scene == Scene::MacBinHex {
                    assert_eq!(view.format, "binhex");
                    assert_eq!(view.inspector_tab, 1);
                    assert_eq!(view.selected_size, Some(406));
                }
                if scene == Scene::GptPartition {
                    assert_eq!(view.inspector_tab, 1);
                    assert_eq!(view.selected_entry, "Partition 2 - Files.img");
                    assert_eq!(view.selected_size, Some(32_768));
                } else if matches!(
                    view.format.as_str(),
                    "fat" | "exfat" | "ntfs" | "ext4" | "squashfs" | "cramfs"
                ) {
                    assert_eq!(view.selected_size, Some(expected.unwrap().len() as u64));
                }
                assert_eq!(view.preview.as_deref(), expected);
                assert!(!view.picker_pending);
                assert_eq!(
                    view.image_size,
                    (scene == Scene::ResourceBitmap).then_some([16, 16])
                );
                assert_eq!(view.missing.is_some(), scene == Scene::InstallerMedia);
                if scene == Scene::InstallerMedia {
                    assert_eq!(view.missing.as_deref(), Some("notes.cab"));
                    let (label, clip) = painted_text_rect(&output, "This file needs “notes.cab”.")
                        .expect("visible cabinet notice");
                    assert!(clip.contains_rect(label));
                }
                break;
            }
            assert!(Instant::now() < deadline, "{scene:?}: {}", workspace.status);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn installer_media_is_chosen_only_on_request_and_cancel_keeps_raw_streams() {
    const EXTERNAL: &[u8] = include_bytes!("../../../../tests/fixtures/compound/external.msi");
    const LOOSE: &[u8] = include_bytes!("../../../../tests/fixtures/compound/loose.msi");
    const CAB: &[u8] = include_bytes!("../../../../tests/fixtures/compound/notes.cab");
    for (bytes, entry, media, content) in [
        (
            EXTERNAL,
            "Files/Field Notes/Docs/Guide.txt",
            "notes.cab",
            CAB,
        ),
        (
            LOOSE,
            "Files/Read me.txt",
            "Read me.txt",
            b"Read me.\n".as_slice(),
        ),
    ] {
        let context = egui::Context::default();
        let fixture = Fixture::new(b"entry.txt");
        let installer = fixture.directory.join("Files.msi");
        let other = fixture.directory.join("chosen.data");
        fs::write(&installer, bytes).unwrap();
        let mut workspace = ArchiveWorkspace::default();
        workspace.set_desktop(Arc::new(Shown::default()));
        workspace.open(installer, &context);
        finish_job(&mut workspace);
        workspace.set_view(ViewMode::FlatList, &context);
        finish_job(&mut workspace);
        select_entry(&mut workspace, entry);
        let id = workspace.selected.unwrap();
        let original = workspace.document.clone().unwrap();
        assert!(original.entry(id).is_some());
        assert!(
            original
                .snapshot
                .check_entry(EntryAccess::Preview, id)
                .is_err()
        );
        assert!(
            original
                .snapshot
                .entries
                .iter()
                .any(|e| e.name.display == "Raw storage/!File")
        );
        workspace.preview_selected(&context);
        assert!(workspace.native_picker_request.is_none());
        assert!(workspace.sidecar_choice.is_none());
        workspace.open_preview_window(&context);
        assert!(matches!(
            workspace.native_picker_request.take(),
            Some(crate::NativePickerPurpose::Sidecar)
        ));
        assert!(workspace.preview_window.is_none());
        assert_eq!(workspace.sidecar_choice.as_ref().unwrap().native, media);
        workspace.sidecar_chosen(None, &context);
        assert!(Arc::ptr_eq(&original, workspace.document.as_ref().unwrap()));
        assert!(workspace.sidecar_files.is_none());
        assert_eq!(workspace.selected, Some(id));
        workspace.preview_requested(&context);
        assert!(matches!(
            workspace.native_picker_request.take(),
            Some(crate::NativePickerPurpose::Sidecar)
        ));
        fs::write(&other, b"wrong").unwrap();
        workspace.sidecar_chosen(Some(other.clone()), &context);
        finish_job(&mut workspace);
        assert!(Arc::ptr_eq(&original, workspace.document.as_ref().unwrap()));
        assert!(workspace.sidecar_files.is_none());
        assert!(workspace.error.is_some());
        fs::write(&other, content).unwrap();
        workspace.open_preview_window(&context);
        assert!(matches!(
            workspace.native_picker_request.take(),
            Some(crate::NativePickerPurpose::Sidecar)
        ));
        workspace.sidecar_chosen(Some(other.clone()), &context);
        finish_job(&mut workspace);
        let document = workspace.document.as_ref().unwrap();
        assert!(
            document
                .snapshot
                .check_entry(EntryAccess::Preview, id)
                .is_ok(),
            "{:?}",
            workspace.error
        );
        assert_eq!(workspace.sidecar_files.as_ref().unwrap().1[0].1, other);
        assert_eq!(workspace.selected, Some(id));
    }
}

#[test]
fn choosing_a_missing_file_does_not_replace_another_document() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"entry.txt");
    let path = fixture.directory.join("Test.msi");
    fs::write(
        &path,
        include_bytes!("../../../../tests/fixtures/compound/loose.msi"),
    )
    .unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path, &context);
    finish_job(&mut workspace);
    workspace.set_view(ViewMode::FlatList, &context);
    finish_job(&mut workspace);
    select_entry(&mut workspace, "Files/Read me.txt");
    workspace.open_preview_window(&context);
    assert!(matches!(
        workspace.native_picker_request.take(),
        Some(crate::NativePickerPurpose::Sidecar)
    ));
    let choice = workspace.sidecar_choice.take().unwrap();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let usual = workspace.document.clone().unwrap();
    workspace.sidecar_choice = Some(choice);
    workspace.sidecar_chosen(Some(fixture.path.clone()), &context);
    assert!(Arc::ptr_eq(&usual, workspace.document.as_ref().unwrap()));
    assert!(workspace.sidecar_files.is_none());
    assert!(workspace.current.is_none());
}

/// A desktop that only records what it was asked to show.
#[derive(Default)]
pub(super) struct Shown(pub(super) std::sync::Mutex<Vec<PathBuf>>);

impl crate::Desktop for Shown {
    fn reveal(&self, path: &Path) -> Result<(), String> {
        self.0.lock().unwrap().push(path.to_owned());
        Ok(())
    }

    fn system(&self) -> String {
        "TestOS".into()
    }

    fn trash(&self, _: Option<raw_window_handle::RawWindowHandle>) -> crate::TrashFile {
        Box::new(|_| Err("no Trash in tests".into()))
    }
}

/// Application lists that record which type was asked and what opened.
#[derive(Default)]
pub(super) struct Apps {
    asked: std::sync::Mutex<Vec<String>>,
    opened: std::sync::Mutex<Vec<(PathBuf, String, String)>>,
}

impl crate::Applications for Apps {
    fn list(
        &self,
        name: &str,
        _icon_pixels: Option<u16>,
    ) -> Result<Vec<crate::Application>, String> {
        self.asked.lock().unwrap().push(name.to_owned());
        // ArcForge registered as the default, as it may be for ZIP files.
        Ok(vec![
            crate::Application {
                id: "arcforge".into(),
                name: "ArcForge".into(),
                default: true,
                #[cfg(windows)]
                windows_icon: None,
            },
            crate::Application {
                id: "viewer".into(),
                name: "Viewer".into(),
                default: false,
                #[cfg(windows)]
                windows_icon: None,
            },
        ])
    }

    fn open(
        &self,
        path: &Path,
        listed_for: &str,
        application: &crate::Application,
    ) -> Result<(), String> {
        self.opened.lock().unwrap().push((
            path.to_owned(),
            listed_for.to_owned(),
            application.id.clone(),
        ));
        Ok(())
    }

    fn chooser(&self, _: crate::AlertParent) -> Option<crate::ChooserFuture> {
        None
    }
}

/// Open `bytes` as fixture.zip and return the alert it asks, if any.
fn failed_open(
    bytes: &[u8],
    desktop: Option<Arc<Shown>>,
    context: &egui::Context,
) -> (Fixture, ArchiveWorkspace, Option<crate::NativeAlert>) {
    failed_open_with(bytes, desktop, Some(Arc::new(Apps::default())), context)
}

fn failed_open_with(
    bytes: &[u8],
    desktop: Option<Arc<Shown>>,
    applications: Option<Arc<Apps>>,
    context: &egui::Context,
) -> (Fixture, ArchiveWorkspace, Option<crate::NativeAlert>) {
    let fixture = Fixture::new(b"entry.txt");
    fs::write(&fixture.path, bytes).unwrap();
    let mut workspace = ArchiveWorkspace::default();
    if let Some(desktop) = desktop {
        workspace.set_desktop(desktop);
    }
    if let Some(applications) = applications {
        workspace.set_applications(applications);
    }
    workspace.open(fixture.path.clone(), context);
    finish_job(&mut workspace);
    let alert = workspace.open_failure_alert();
    (fixture, workspace, alert)
}

fn labels(alert: &crate::NativeAlert) -> Vec<String> {
    alert
        .actions
        .iter()
        .map(|action| action.label.to_string())
        .collect()
}

/// The fixture ZIP cut off before its central directory.
fn incomplete() -> Vec<u8> {
    let bytes = stored_zip_entries(&[(b"a.txt", b"first"), (b"b.txt", b"second")]);
    let directory = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    bytes[..directory].to_vec()
}

#[test]
fn each_case_offers_only_the_actions_that_can_work() {
    let context = egui::Context::default();
    let desktop = || Some(Arc::new(Shown::default()));
    let reveal = FailureAction::Reveal.label();

    let (_fixture, workspace, alert) = failed_open(&incomplete(), desktop(), &context);
    let alert = alert.expect("an alert");
    assert_eq!(alert.question, "“fixture.zip” is incomplete.");
    assert_eq!(labels(&alert), [FailureAction::ScanEntries.label(), reveal]);
    assert!(!alert.loses_data);
    assert!(
        alert
            .details
            .as_deref()
            .is_some_and(|text| !text.is_empty())
    );
    assert!(workspace.document.is_none());
    assert_eq!(workspace.status, alert.question);
    // The alert shows the explanation and the technical reason; the error
    // bar does not repeat them behind it (#504).
    assert_eq!(workspace.error, None);

    let (_fixture, _, alert) = failed_open(b"%PDF-1.7\n%...", desktop(), &context);
    let alert = alert.unwrap();
    assert_eq!(
        alert.question,
        "“fixture.zip” is not an archive, but ArcForge can look inside."
    );
    assert!(alert.detail.contains("PDF document"), "{}", alert.detail);
    // Nothing failed, so there is no error icon.
    assert_eq!(alert.kind, AlertKind::Question);
    assert_eq!(
        labels(&alert),
        [
            if cfg!(target_os = "windows") {
                "Look inside"
            } else {
                "Look Inside"
            },
            FailureAction::OpenInDefaultApp.label(),
        ]
    );

    let (_fixture, _, alert) = failed_open(b"StuffIt!more", desktop(), &context);
    let alert = alert.unwrap();
    assert_eq!(
        alert.question,
        "“fixture.zip” is a StuffIt X archive, which ArcForge cannot open yet."
    );
    assert_eq!(labels(&alert), [reveal]);

    // A RAR that ArcForge reads but this file breaks: Repair… writes a
    // repaired copy from a recovery record found in its bytes (#83), and
    // another archiver is offered too.
    let (_fixture, _, alert) = failed_open(b"Rar!\x1a\x07\x01\x00more", desktop(), &context);
    let alert = alert.unwrap();
    assert_eq!(alert.question, "“fixture.zip” is damaged.");
    assert!(
        alert
            .detail
            .starts_with("This RAR archive cannot be read: ")
    );
    assert_eq!(
        labels(&alert),
        [
            FailureAction::Repair.label(),
            FailureAction::OpenInDefaultApp.label()
        ]
    );

    let (_fixture, _, alert) = failed_open(b"", desktop(), &context);
    let alert = alert.unwrap();
    assert_eq!(alert.question, "“fixture.zip” is empty.");
    assert_eq!(labels(&alert), [reveal]);

    // A program is never handed to an application from here.
    let (_fixture, _, alert) = failed_open(b"MZ\x90\x00program", desktop(), &context);
    let alert = alert.unwrap();
    assert_eq!(
        alert.question,
        "“fixture.zip” is a Windows program, not an archive."
    );
    assert_eq!(labels(&alert), [reveal]);
    assert!(!alert.detail.contains("application"), "{}", alert.detail);

    // Without the platform's application lists the file cannot be opened
    // by its content, so Open in Default App is left out.
    let (_fixture, _, alert) = failed_open_with(b"%PDF-1.7\n%...", desktop(), None, &context);
    let offered = alert.map(|alert| labels(&alert)).unwrap_or_default();
    assert_eq!(offered.len(), 2, "{offered:?}");
    assert!(offered[0].starts_with("Look"), "{offered:?}");
    assert_eq!(offered[1], reveal);

    // Nothing to offer without a file manager: the window says why, with
    // no alert that has only Cancel.
    let (_fixture, workspace, alert) = failed_open(b"", None, &context);
    assert!(alert.is_none());
    assert_eq!(workspace.status, "“fixture.zip” is empty.");
}

#[test]
fn the_owned_open_failure_blocks_the_workspace_until_answered() {
    let context = egui::Context::default();
    let (_fixture, mut workspace, _) = failed_open(&incomplete(), None, &context);
    let response = Arc::new(std::sync::Mutex::new(None));
    let presenter_response = Arc::clone(&response);
    workspace.set_native_alerts(Box::new(move |_, _| {
        let response = Arc::clone(&presenter_response);
        Box::pin(std::future::poll_fn(move |_| {
            response
                .lock()
                .unwrap()
                .take()
                .map_or_else(|| std::task::Poll::Pending, std::task::Poll::Ready)
        }))
    }));
    let diagnosis = workspace.error.clone();
    // Open may be requested after the worker reports failure but before the
    // native window has been presented.
    workspace.request_open_archive();
    assert!(workspace.native_picker_request.is_some());
    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(
        workspace.error, diagnosis,
        "an already queued picker must not try to present behind the report"
    );
    assert!(workspace.native_picker_request.is_none());

    workspace.request_open_archive();
    assert!(
        workspace.native_picker_request.is_none(),
        "Open must not queue a picker behind the modal alert"
    );
    assert!(!workspace.toolbar_state().can_open);
    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert!(!workspace.show_open_path);
    assert!(workspace.hold_window_close());

    *response.lock().unwrap() = Some(NativeAlertAnswer::Cancel);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.document.is_none());
    assert!(workspace.toolbar_state().can_open);
    workspace.request_open_archive();
    assert!(workspace.native_picker_request.is_some());
}

/// The error bar stays empty behind an alert that shows the reason, and
/// says it when the alert cannot be shown at all (#504).
#[test]
fn the_error_bar_explains_an_open_failure_only_when_no_alert_can() {
    let context = egui::Context::default();
    let (_fixture, mut workspace, alert) = failed_open(&incomplete(), None, &context);
    let technical = alert.and_then(|alert| alert.details).expect("details");
    assert_eq!(workspace.error, None);
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Unavailable(
            "no alert helper".into(),
        )))
    }));
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.open_failure.is_none());
    let error = workspace.error.as_deref().expect("the window says why");
    assert!(error.contains("Technical detail: "), "{error}");
    assert!(error.contains(&technical), "{error}");
    assert_eq!(workspace.status, "“fixture.zip” is incomplete.");
}

#[test]
fn the_open_failure_waits_for_an_existing_native_picker() {
    let context = egui::Context::default();
    let (_fixture, mut workspace, _) = failed_open(&incomplete(), None, &context);
    let shown = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let presented = Arc::clone(&shown);
    workspace.set_native_alerts(Box::new(move |_, _| {
        presented.store(true, std::sync::atomic::Ordering::Relaxed);
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    workspace.native_picker = Some(PendingNativePicker {
        generation: workspace.generation,
        purpose: NativePickerPurpose::OpenArchive,
        future: Box::pin(std::future::ready(Ok(None))),
        waker: Waker::noop().clone(),
    });

    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(!shown.load(std::sync::atomic::Ordering::Relaxed));
    assert!(matches!(workspace.open_failure, Some(Pending::Ask(_))));
    assert!(!workspace.native_picker_pending());

    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(shown.load(std::sync::atomic::Ordering::Relaxed));
    assert!(workspace.open_failure.is_none());
}

#[cfg(feature = "native-capture")]
#[test]
fn scan_for_entries_capture_reports_the_read_only_status_after_switching_tabs() {
    use crate::native_capture::{ReadyScene, Scene};

    let fixture = Fixture::new(b"unused.txt");
    let bytes = stored_zip_entries(&[(b"one.txt", b"first")]);
    let directory = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    fs::write(fixture.directory.join("Download.zip"), &bytes[..directory]).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        filesystem: Some(FilesystemBrowser::without_platform_places(context.clone()).unwrap()),
        filesystem_initialized: true,
        ..ArchiveWorkspace::default()
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    for pass in 0.. {
        native_workspace_frame(
            &context,
            &mut workspace,
            egui::vec2(1280.0, 800.0),
            pass,
            vec![],
        );
        if let Some(ready) = workspace
            .prepare_native_capture(Scene::ScannedInfo, &context, &fixture.path)
            .unwrap()
        {
            let ReadyScene::ScannedInfo(view) = ready else {
                panic!("expected the recovered listing");
            };
            assert_eq!(view.entries, 1);
            assert_eq!(view.inspector_tab, 1);
            assert_eq!(view.error, None);
            assert_eq!(
                view.damage_warning,
                Some("The archive's directory is missing or damaged.")
            );
            assert_eq!(
                view.status,
                "1 entry recovered from local headers · Read-only · “Download.zip”"
            );
            return;
        }
        assert!(Instant::now() < deadline, "the scan did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn scan_for_entries_keeps_the_early_stop_reason_and_unrelated_errors() {
    let context = egui::Context::default();
    let mut bytes = incomplete();
    bytes.extend_from_slice(b"PK\x03\x04");
    let (fixture, mut workspace, _) = failed_open(&bytes, None, &context);
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("the scan is offered");
    };
    workspace.answer_open_failure(&failed, Some(FailureAction::ScanEntries), &context);
    finish_job(&mut workspace);

    assert_eq!(workspace.error, None);
    assert!(workspace.status.contains("Read-only"));
    assert!(workspace.status.contains("Partial scan"));
    workspace.show_inspector = false;
    let shown = frame(&mut workspace);
    assert!(shown.contains("The scan stopped early"));
    assert!(shown.contains("inside a header"));
    assert_eq!(
        shown
            .matches("The archive's directory is missing or damaged.")
            .count(),
        1
    );

    // Reporting other files from the same open request precedes the scan summary.
    workspace.error = Some("Another file could not be opened.".into());
    workspace.describe_recovered();
    let shown = frame(&mut workspace);
    assert!(shown.contains("Another file could not be opened."));
    assert!(shown.contains("The scan stopped early"));
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
}

#[test]
#[cfg(target_os = "macos")]
fn macos_replacement_keeps_the_first_archive_until_the_recovered_listing_arrives() {
    let previous = Fixture::new(b"notes.txt");
    let broken = Fixture::new(b"other.txt");
    fs::write(&broken.path, incomplete()).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&previous, &context);
    let owner = workspace.document.clone().unwrap();
    let original = fs::read(&broken.path).unwrap();
    for action in [None, Some(FailureAction::ScanEntries)] {
        workspace.open(broken.path.clone(), &context);
        finish_job(&mut workspace);
        let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
            panic!("no recovery choice")
        };
        workspace.answer_open_failure(&failed, action, &context);
        assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &owner));
        finish_job(&mut workspace);
    }
    let recovered = workspace.document.as_ref().unwrap();
    assert_eq!(recovered.snapshot.path(), broken.path);
    assert_eq!(recovered.snapshot.capabilities().format.id, "zip-recovered");
    assert_eq!(recovered.snapshot.entries.len(), 2);
    assert_eq!(fs::read(&broken.path).unwrap(), original);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_replacement_can_retry_after_the_open_file_limit() {
    // Exhaust only a disposable process. The application and other tests
    // retain their own limits and can continue opening archives.
    const CHILD: &str = "ARCFORGE_TEST_LIMITED_OPEN";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", r#"ulimit -n 96 && exec "$@""#, "limited-open"])
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::open_failure::macos_replacement_can_retry_after_the_open_file_limit",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("reopened after file limit"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    let previous = Fixture::new(b"guide.txt");
    let incoming = Fixture::new(b"other.txt");
    let context = egui::Context::default();
    let (mut workspace, _) =
        workspace_with_native_alerts(&previous, &context, NativeAlertAnswer::Cancel);
    workspace.set_desktop(Arc::new(Shown::default()));
    let owner = workspace.document.clone().unwrap();
    let files: Vec<_> = (0..96)
        .map_while(|_| fs::File::open("/dev/null").ok())
        .collect();
    assert!(fs::File::open(&incoming.path).is_err());
    workspace.open(incoming.path.clone(), &context);
    workspace.answer_transition(Decision::Proceed, &context);
    finish_job(&mut workspace);
    drop(files);
    let failed = take_offer(&mut workspace);
    let explanation = failed.diagnosis.failure.explanation();
    assert!(explanation.contains("Close some windows"), "{explanation}");
    workspace.answer_open_failure(&failed, None, &context);
    assert!(Arc::ptr_eq(&owner, workspace.document.as_ref().unwrap()));
    assert!(workspace.has_unsaved_changes() && workspace.toolbar_state().can_save);
    assert!(!workspace.source_changed);
    workspace.open(incoming.path.clone(), &context);
    workspace.answer_transition(Decision::Proceed, &context);
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 0), "other.txt");
    println!("reopened after file limit");
}

#[cfg(target_os = "macos")]
#[test]
fn macos_replacement_validates_a_missing_volume_before_installing_the_set() {
    let previous = Fixture::new(b"guide.txt");
    let folder = tempfile::tempdir().unwrap();
    let parts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/rars/rar50");
    let first = folder.path().join("multivol.part1.rar");
    let other = folder.path().join("multivol.part3.rar");
    for path in [&first, &other] {
        fs::copy(parts.join(path.file_name().unwrap()), path).unwrap();
    }
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&previous, &context);
    workspace.set_desktop(Arc::new(Shown::default()));
    let original = workspace.document.clone().unwrap();
    workspace.open(first.clone(), &context);
    finish_job(&mut workspace);
    let second = parts.join("multivol.part2.rar");
    for file in [Some(other), None, Some(second.clone())] {
        let failed = take_offer(&mut workspace);
        workspace.answer_open_failure(&failed, Some(FailureAction::ChooseFile), &context);
        assert_eq!(
            workspace.native_picker_request.take(),
            Some(crate::NativePickerPurpose::Sidecar)
        );
        assert!(Arc::ptr_eq(&original, workspace.document.as_ref().unwrap()));
        workspace.sidecar_chosen(file.clone(), &context);
        finish_job(&mut workspace);
        if file.is_none() {
            assert!(Arc::ptr_eq(&original, workspace.document.as_ref().unwrap()));
            assert!(!workspace.archive_window_paths().any(|path| path == first));
            workspace.open(first.clone(), &context);
            finish_job(&mut workspace);
        }
    }
    assert_eq!(workspace.document.as_ref().unwrap().snapshot.path(), first);
    assert_eq!(workspace.sidecar_files.unwrap().1[0].1, second);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_replacement_installs_only_the_confirmed_interpretation() {
    let previous = Fixture::new(b"guide.txt");
    let alternate = Fixture::new(b"photo");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&previous, &context);
    workspace.set_desktop(Arc::new(Shown::default()));
    let mut image = b"\x89PNG\r\n\x1a\n".to_vec();
    image.resize(700, 1);
    image.extend_from_slice(&stored_zip_entries(&[(b"a.txt", b"first")]));
    fs::write(&alternate.path, &image).unwrap();
    for confirm in [false, true] {
        workspace.open(alternate.path.clone(), &context);
        finish_job(&mut workspace);
        let failed = take_offer(&mut workspace);
        assert_eq!(entry_name(&workspace, 0), "guide.txt");
        let action = confirm.then(|| failed.actions(true, true).remove(0));
        workspace.answer_open_failure(&failed, action, &context);
        finish_job(&mut workspace);
        assert_eq!(
            entry_name(&workspace, 0),
            if confirm { "a.txt" } else { "guide.txt" }
        );
        assert_eq!(fs::read(&alternate.path).unwrap(), image);
    }
    assert!(
        workspace
            .document
            .unwrap()
            .snapshot
            .capabilities()
            .read_only
            .is_some()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_replacement_can_resolve_a_delta_wim_after_deferring_its_base() {
    let previous = Fixture::new(b"guide.txt");
    let (archive, base) = delta_wim(&previous, "Delta.wim");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&previous, &context);
    workspace.open(archive.clone(), &context);
    finish_job(&mut workspace);
    let failed = take_offer(&mut workspace);
    workspace.answer_open_failure(&failed, None, &context);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        archive
    );
    assert!(workspace.can_choose_missing_source());
    workspace.choose_missing_source();
    assert_eq!(
        workspace.native_picker_request.take(),
        Some(crate::NativePickerPurpose::Sidecar)
    );
    workspace.sidecar_chosen(Some(base), &context);
    finish_job(&mut workspace);
    assert!(
        workspace
            .document
            .unwrap()
            .snapshot
            .missing_source()
            .is_none()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_replacement_keeps_the_current_dictionary_until_a_second_one_opens() {
    let folder = tempfile::tempdir().unwrap();
    let dictionary = folder.path().join("dictionary.dict");
    fs::write(&dictionary, zstd_fixture("zstd/dictionary.dict")).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let first = folder.path().join("First.txt.zst");
    let other = folder.path().join("Other.txt.zst");
    for (archive, accept) in [(&first, true), (&other, false), (&other, true)] {
        fs::write(archive, zstd_fixture("zstd/with-dictionary.zst")).unwrap();
        workspace.open(archive.clone(), &context);
        finish_job(&mut workspace);
        let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
            panic!("no dictionary question")
        };
        workspace.answer_open_failure(&failed, Some(FailureAction::ChooseFile), &context);
        assert!(matches!(
            workspace.native_picker_request.take(),
            Some(NativePickerPurpose::Sidecar)
        ));
        workspace.sidecar_chosen(accept.then(|| dictionary.clone()), &context);
        finish_job(&mut workspace);
        let expected = if accept { archive } else { &first };
        assert_eq!(
            workspace.document.as_ref().unwrap().snapshot.path(),
            expected
        );
        let (source, files) = workspace.sidecar_files.as_ref().unwrap();
        assert_eq!(source, expected);
        assert_eq!(files[0].1, dictionary);
    }
}

#[test]
fn scan_for_entries_opens_a_read_only_recovered_listing() {
    let context = egui::Context::default();
    let (fixture, mut workspace, _) = failed_open(&incomplete(), None, &context);
    let before = fs::read(&fixture.path).unwrap();
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("the scan is offered");
    };
    workspace.answer_open_failure(&failed, Some(FailureAction::ScanEntries), &context);
    finish_job(&mut workspace);

    let document = workspace.document.as_ref().expect("recovered entries");
    assert_eq!(document.snapshot.entries.len(), 2);
    assert_eq!(document.snapshot.capabilities().format.id, "zip-recovered");
    #[cfg(target_os = "macos")]
    assert!(!workspace.can_share_archive());
    assert_eq!(document.snapshot.warnings.len(), 1);
    assert!(document.snapshot.warnings[0].contains("recovered from local headers"));
    assert_eq!(workspace.error, None);
    assert!(workspace.status_bar_visible());
    assert_eq!(
        workspace.status,
        "2 entries recovered from local headers · Read-only · “fixture.zip”"
    );
    workspace.show_inspector = false;
    let shown = frame(&mut workspace);
    assert!(shown.contains(&workspace.status));
    assert_eq!(
        shown
            .matches("The archive's directory is missing or damaged.")
            .count(),
        1
    );

    fn has_damage_warning(shape: &egui::Shape, color: egui::Color32) -> bool {
        match shape {
            egui::Shape::Text(text) => {
                text.galley.job.text == "The archive's directory is missing or damaged."
                    && text
                        .galley
                        .job
                        .sections
                        .iter()
                        .any(|section| section.format.color == color)
            }
            egui::Shape::Vec(shapes) => shapes.iter().any(|s| has_damage_warning(s, color)),
            _ => false,
        }
    }

    let output = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1100.0, 680.0),
        5,
        vec![],
    );
    let warning = context.global_style().visuals.error_fg_color;
    assert!(
        output
            .shapes
            .iter()
            .any(|s| has_damage_warning(&s.shape, warning)),
        "the damage warning must use the active theme's error color"
    );
    let state = workspace.toolbar_state();
    assert!(state.can_extract_all, "recovered entries can be extracted");
    assert!(
        !state.can_delete && !state.can_rename && !state.can_save_as,
        "and nothing else"
    );
    assert_eq!(
        fs::read(&fixture.path).unwrap(),
        before,
        "the scan only reads"
    );
}

#[test]
fn a_scan_answered_after_another_archive_opened_leaves_that_archive_alone() {
    let context = egui::Context::default();
    let (broken, mut workspace, _) = failed_open(&incomplete(), None, &context);
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("the scan is offered");
    };
    // The alert is still up when another archive is opened, from Finder for
    // example, and gets staged edits.
    let other = Fixture::new(b"entry.txt");
    workspace.open(other.path.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some());
    let generation = workspace.generation;

    workspace.answer_open_failure(&failed, Some(FailureAction::ScanEntries), &context);
    let document = workspace
        .document
        .as_ref()
        .expect("the newer archive stays");
    assert_eq!(document.snapshot.path(), other.path);
    assert_eq!(workspace.generation, generation, "nothing new was opened");
    assert_eq!(
        workspace.status,
        "“fixture.zip” was not scanned: another archive was opened."
    );
    drop(broken);

    // A failure not yet shown is dropped when another archive opens.
    let (_broken, mut workspace, _) = failed_open(&incomplete(), None, &context);
    assert!(matches!(workspace.open_failure, Some(Pending::Ask(_))));
    workspace.open(other.path.clone(), &context);
    assert!(workspace.open_failure.is_none());
}

/// The alert of a PDF lists the files in it (#1072).
#[test]
fn a_pdf_opens_as_the_list_of_its_files() {
    let context = egui::Context::default();
    let choose = |workspace: &mut ArchiveWorkspace| {
        let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
            panic!("Look Inside is offered");
        };
        let actions = workspace.failure_actions(&failed);
        let action = actions
            .into_iter()
            .find(|action| matches!(action, FailureAction::OpenAs { .. }))
            .unwrap();
        workspace.answer_open_failure(&failed, Some(action), &context);
        finish_job(workspace);
    };
    let bytes = include_bytes!("../../../../tests/fixtures/pdf/files.pdf");
    let (_fixture, mut workspace, _) = failed_open(bytes, None, &context);
    choose(&mut workspace);
    let document = workspace.document.as_ref().expect("the list opens");
    let entries = &document.snapshot.entries;
    assert!(
        entries
            .iter()
            .any(|entry| entry.name.display == "notes.txt")
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.name.display == "Images/0002.jpg")
    );

    // One with a password asks for it, and keeps the choice for the retry.
    let bytes = include_bytes!("../../../../tests/fixtures/pdf/rc4-128.pdf");
    let (_fixture, mut workspace, _) = failed_open(bytes, None, &context);
    workspace.set_native_password_prompt(Box::new(|_, _| Box::pin(std::future::pending())));
    choose(&mut workspace);
    assert!(workspace.document.is_none());
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.password_on_screen(), "{}", workspace.status);

    // A reader that fails is not offered again.
    let (_fixture, mut workspace, _) = failed_open(b"%PDF-1.7\n%...", None, &context);
    choose(&mut workspace);
    assert!(workspace.document.is_none());
    let alert = workspace.open_failure_alert();
    let labels = alert.map(|alert| labels(&alert)).unwrap_or_default();
    assert!(
        !labels.iter().any(|label| label.starts_with("Look")),
        "{labels:?}"
    );
}

#[test]
fn open_in_default_app_goes_by_content_not_by_the_name() {
    let context = egui::Context::default();
    let applications = Arc::new(Apps::default());
    let (fixture, mut workspace, _) = failed_open_with(
        b"%PDF-1.7\n%...",
        None,
        Some(applications.clone()),
        &context,
    );
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("Open in Default App is offered");
    };
    workspace.answer_open_failure(&failed, Some(FailureAction::OpenInDefaultApp), &context);
    let deadline = Instant::now() + Duration::from_secs(5);
    while applications.opened.lock().unwrap().is_empty() {
        assert!(Instant::now() < deadline, "nothing was opened");
        std::thread::sleep(Duration::from_millis(2));
    }
    // The PDF application, found for "document.pdf", opens fixture.zip;
    // ArcForge, the default for the name, is passed over.
    assert_eq!(
        *applications.opened.lock().unwrap(),
        [(
            fixture.path.clone(),
            "document.pdf".to_owned(),
            "viewer".to_owned()
        )]
    );
    assert!(
        !applications
            .asked
            .lock()
            .unwrap()
            .iter()
            .any(|name| name.ends_with(".zip"))
    );
}

#[test]
fn show_in_the_file_manager_reveals_the_file() {
    let context = egui::Context::default();
    let desktop = Arc::new(Shown::default());
    let (fixture, mut workspace, _) = failed_open(b"", Some(desktop.clone()), &context);
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("Show is offered");
    };
    workspace.answer_open_failure(&failed, Some(FailureAction::Reveal), &context);
    let deadline = Instant::now() + Duration::from_secs(5);
    while desktop.0.lock().unwrap().is_empty() {
        assert!(Instant::now() < deadline, "the file was not shown");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        *desktop.0.lock().unwrap(),
        std::slice::from_ref(&fixture.path)
    );
}

/// An image with a ZIP appended is not opened by guessing: the alert
/// offers the ZIP, which then opens read-only with where it came from in
/// Info, and the image's application (#53).
#[test]
fn a_file_with_an_archive_inside_offers_open_as_and_opens_it_read_only() {
    let context = egui::Context::default();
    let mut image = b"\x89PNG\r\n\x1a\n".to_vec();
    image.resize(700, 1);
    image.extend_from_slice(&stored_zip_entries(&[(b"a.txt", b"first")]));
    let (fixture, mut workspace, alert) =
        failed_open(&image, Some(Arc::new(Shown::default())), &context);
    let alert = alert.expect("an alert");
    assert_eq!(alert.question, "“fixture.zip” has an archive inside it.");
    assert!(
        alert.detail.contains("the ZIP archive at byte 700."),
        "{}",
        alert.detail
    );
    // The interpretation ID is in Details, and the choice is a question:
    // no error icon and no error bar behind the alert.
    assert!(
        alert
            .details
            .as_deref()
            .is_some_and(|details| details.contains("zip@700"))
    );
    assert_eq!(alert.kind, AlertKind::Question);
    assert_eq!(workspace.error, None);
    // The image's own application still opens it as the image it starts
    // as.
    assert_eq!(
        labels(&alert),
        ["Open as ZIP", FailureAction::OpenInDefaultApp.label()]
    );
    assert!(workspace.document.is_none());

    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("Open As is offered");
    };
    let action = failed.actions(true, true).remove(0);
    workspace.answer_open_failure(&failed, Some(action), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().expect("the ZIP opened");
    assert_eq!(document.snapshot.entries.len(), 1);
    let reason = document.snapshot.capabilities().read_only.clone();
    assert!(
        reason
            .as_deref()
            .is_some_and(|reason| reason.contains("part of a larger file")),
        "{reason:?}"
    );
    let rows = crate::location_rows(&document.snapshot, arcforge_core::Level::Ultimate);
    assert_eq!(rows, [("Opened as", "ZIP archive at byte 700".to_owned())]);
    let state = workspace.toolbar_state();
    assert!(state.can_extract_all);
    assert!(!state.can_delete && !state.can_rename && !state.can_save_as);
    assert_eq!(fs::read(&fixture.path).unwrap(), image);

    // An answer after another archive opened leaves that archive alone.
    let (_other, mut workspace, _) = failed_open(&image, None, &context);
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("Open As is offered");
    };
    let valid = Fixture::new(b"entry.txt");
    workspace.open(valid.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.answer_open_failure(
        &failed,
        Some(failed.actions(false, false).remove(0)),
        &context,
    );
    assert_eq!(
        workspace.status,
        "“fixture.zip” was not opened: another archive was opened."
    );
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        valid.path
    );
}

/// Each way to read a file has its own button, and two of one format say
/// where each starts, so no two read alike (#53).
#[test]
fn every_interpretation_has_a_button_that_reads_unlike_the_others() {
    use crate::open_failure::{needs_review_sheet, open_as_labels};
    let places = [("ZIP", 100), ("RAR", 2_000), ("ZIP", 1_234_567), ("", 9)];
    assert_eq!(
        open_as_labels(&places, false),
        [
            "Open as ZIP at Byte 100",
            "Open as RAR",
            "Open as ZIP at Byte 1,234,567",
            "Open as Archive"
        ]
    );
    assert_eq!(
        open_as_labels(&places, true),
        [
            "Open as ZIP at byte 100",
            "Open as RAR",
            "Open as ZIP at byte 1,234,567",
            "Open as archive"
        ]
    );
    // rfd's AppKit alert has room for two buttons beside Cancel; more go
    // to the shell's NSAlert sheet. A shell presenter, as on Windows and
    // Linux, shows any number itself.
    assert!(!needs_review_sheet(false, true, 2));
    assert!(needs_review_sheet(false, true, 3));
    assert!(!needs_review_sheet(true, true, 3));
    assert!(!needs_review_sheet(false, false, 3));
}

/// A program followed by a RAR and then a ZIP, and the ZIP's offset.
fn program_with_rar_and_zip(fixture: &Fixture) -> (Vec<u8>, u64) {
    use arcforge_core::archive::rar::{RarVersion, RarWriteOptions};
    use arcforge_core::archive::{
        CreateFormat, CreateOptions, InputLimits, StreamLimits, create_archive,
        plan_new_archive_inputs,
    };
    let input = fixture.directory.join("in-rar.txt");
    fs::write(&input, b"from the RAR").unwrap();
    let rar = fixture.directory.join("inner.rar");
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(&[input], &InputLimits::default(), &cancel).unwrap();
    create_archive(
        &inputs,
        &rar,
        &CreateOptions {
            format: CreateFormat::Rar(RarWriteOptions {
                version: RarVersion::Rar5,
                level: 1,
                solid: false,
                volume_size: None,
                recovery_record: None,
                recovery_volumes: None,
            }),
            ..CreateOptions::default()
        },
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let mut bytes = b"MZ\x90\0".to_vec();
    bytes.resize(4096, 0);
    bytes.extend_from_slice(&fs::read(&rar).unwrap());
    let zip = bytes.len() as u64;
    bytes.extend_from_slice(&stored_zip_entries(&[(b"in-zip.txt", b"from the ZIP")]));
    (bytes, zip)
}

fn current_interpretation(workspace: &ArchiveWorkspace) -> String {
    let document = workspace.document.as_ref().expect("an open document");
    let location = document.snapshot.location.as_ref().expect("a location");
    location.current().unwrap().interpretation.id.clone()
}

#[test]
fn nsis_opens_as_files_and_can_switch_to_the_enclosing_program() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"nested.txt");
    let bytes = include_bytes!("../../../../tests/fixtures/nsis/solid-lzma.bin");
    fs::write(&fixture.path, bytes).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    assert_eq!(current_interpretation(&workspace), "nsis@5632");
    let doc = workspace.document.as_ref().unwrap();
    assert!(
        doc.snapshot
            .entries
            .iter()
            .any(|e| e.name.display == "Guides/Second.txt")
    );
    assert!(!doc.snapshot.capabilities().format.write);
    assert!(workspace.toolbar_state().can_open_as);
    workspace.dispatch_command(
        WorkspaceCommand::OpenAsInterpretation("pe@0".into()),
        &context,
    );
    finish_job(&mut workspace);
    assert_eq!(current_interpretation(&workspace), "pe@0");
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes.as_slice());
}

#[test]
fn inno_opens_as_files_and_can_switch_to_the_enclosing_program() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"nested.txt");
    let bytes = include_bytes!("../../../../tests/fixtures/inno/solid-zip.bin");
    fs::write(&fixture.path, bytes).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    assert_eq!(current_interpretation(&workspace), "inno@1024");
    let doc = workspace.document.as_ref().unwrap();
    assert!(
        doc.snapshot
            .entries
            .iter()
            .any(|e| e.name.display == "Guides/Second.txt")
    );
    assert!(!doc.snapshot.capabilities().format.write);
    assert!(workspace.toolbar_state().can_open_as);
    workspace.dispatch_command(
        WorkspaceCommand::OpenAsInterpretation("pe@0".into()),
        &context,
    );
    finish_job(&mut workspace);
    assert_eq!(current_interpretation(&workspace), "pe@0");
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes.as_slice());
}

#[test]
fn the_disk_outline_tells_a_named_partition_from_the_complete_image() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"nested.txt");
    let bytes = include_bytes!("../../../../tests/fixtures/disk/gpt-4096.img");
    fs::write(&fixture.path, bytes).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    assert_eq!(current_interpretation(&workspace), "gpt@0");
    assert!(arcforge_core::archive::support::opens_extension("img"));
    let snapshot = &workspace.document.as_ref().unwrap().snapshot;
    let partition = &snapshot.entries[1];
    assert_eq!(partition.name.display, "Partition 2 - Files.img");
    assert_eq!(partition.size, 8 * 4096);
    let properties = arcforge_core::archive::entry_properties(snapshot, partition);
    assert!(
        properties
            .format_details
            .iter()
            .any(|d| d.label == "Byte offset" && d.value == "204800")
    );
    for (after, count) in [("raw-disk@0", 1), ("gpt@0", 2)] {
        assert!(workspace.toolbar_state().can_open_as);
        workspace.dispatch_command(
            WorkspaceCommand::OpenAsInterpretation(after.into()),
            &context,
        );
        finish_job(&mut workspace);
        assert_eq!(current_interpretation(&workspace), after);
        let doc = &workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(doc.entries.len(), count);
        assert!(!doc.capabilities().format.write);
    }
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes.as_slice());
}

#[test]
fn firmware_views_open_the_decoded_entry_as_data() {
    let context = egui::Context::default();
    for (kind, input, path, _) in [
        (
            "ihex",
            include_bytes!("../../../../tests/fixtures/firmware/sparse.ihex").as_slice(),
            "Data/0xFFFFFE00.bin",
            b"offset two\n".to_vec(),
        ),
        (
            "uefi",
            include_bytes!("../../../../tests/fixtures/firmware/nested.fv").as_slice(),
            "Files/001/Sections/002/Decoded/001/Data.bin",
            b"Archive section\n".repeat(20),
        ),
    ] {
        let fixture = Fixture::new(b"nested.txt");
        fs::write(&fixture.path, input).unwrap();
        let workspace = opened_workspace(&fixture, &context);
        let doc = workspace.document.as_ref().unwrap();
        assert_eq!(doc.snapshot.capabilities().format.id, kind);
        assert!(!doc.snapshot.capabilities().format.write);
        assert!(
            doc.snapshot
                .entries
                .iter()
                .any(|entry| entry.name.display == path)
        );
        assert_eq!(fs::read(&fixture.path).unwrap(), input);
    }
}

#[test]
fn apple_archive_lists_the_payload_before_any_extraction() {
    let context = egui::Context::default();
    for (name, bytes, root) in [
        (
            "Travel.aar",
            include_bytes!("../../../../tests/fixtures/apple-archive/linked.aar").as_slice(),
            "",
        ),
        (
            "Sample.pkg",
            include_bytes!("../../../../tests/fixtures/apple-archive/example.pkg").as_slice(),
            "Example/",
        ),
    ] {
        let fixture = Fixture::new(b"nested.txt");
        fs::write(&fixture.path, bytes).unwrap();
        let workspace = opened_workspace(&fixture, &context);
        let doc = workspace.document.as_ref().unwrap();
        let format = if root.is_empty() { "aar" } else { "pkg" };
        assert_eq!(doc.snapshot.capabilities().format.id, format, "{name}");
        assert!(
            doc.snapshot
                .entries
                .iter()
                .any(|e| e.name.display == format!("{root}Documents/Notes.txt"))
        );
        assert!(!doc.snapshot.capabilities().format.write);
        assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
    }
}

#[test]
fn pe_resource_views_can_switch_to_the_zip_and_back_with_open_as() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"nested.txt");
    let mut image = include_bytes!("../../../../tests/fixtures/object-views/bitmap.bin").to_vec();
    let payload = format!("zip@{}", image.len());
    image.extend(fs::read(&fixture.path).unwrap());
    fs::write(&fixture.path, &image).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    for (before, after, listed) in [
        ("pe@0", payload.as_str(), "Converted/BITMAP/103/1033.bmp"),
        (payload.as_str(), "pe@0", "nested.txt"),
    ] {
        assert_eq!(current_interpretation(&workspace), before);
        assert!(workspace.toolbar_state().can_open_as);
        let snapshot = &workspace.document.as_ref().unwrap().snapshot;
        assert!(snapshot.entries.iter().any(|e| e.name.display == listed));
        let menu = workspace.open_as_menu();
        let [
            crate::MenuEntry::Item {
                command: crate::MenuCommand::Workspace(command),
                enabled: true,
                ..
            },
        ] = menu.as_slice()
        else {
            panic!("{menu:?}");
        };
        assert_eq!(
            *command,
            WorkspaceCommand::OpenAsInterpretation(after.into())
        );
        workspace.dispatch_command(command.clone(), &context);
        finish_job(&mut workspace);
    }
    assert_eq!(current_interpretation(&workspace), "pe@0");
    assert_eq!(fs::read(&fixture.path).unwrap(), image);
}

/// Neither archive after a program opens by default; each has a button.
/// The one that opened offers the other with File > Open As and in the
/// Info card's context menu, and a choice made for an earlier document
/// changes nothing (#53).
#[test]
fn open_as_offers_each_archive_and_reopens_the_file_as_another() {
    let context = egui::Context::default();
    let scratch = Fixture::new(b"entry.txt");
    let (bytes, zip_offset) = program_with_rar_and_zip(&scratch);
    let zip_id = format!("zip@{zip_offset}");
    let (fixture, mut workspace, alert) =
        failed_open(&bytes, Some(Arc::new(Shown::default())), &context);
    let alert = alert.expect("an alert");
    assert_eq!(labels(&alert), ["Open as RAR", "Open as ZIP"]);
    let keys: Vec<_> = alert
        .actions
        .iter()
        .map(|action| action.access_key)
        .collect();
    assert_eq!(keys, ['R', 'Z']);
    assert!(!workspace.toolbar_state().can_open_as);

    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("Open As is offered");
    };
    let open_zip = failed.actions(true, true).remove(1);
    workspace.answer_open_failure(&failed, Some(open_zip), &context);
    finish_job(&mut workspace);
    assert_eq!(current_interpretation(&workspace), zip_id);
    let rows = crate::location_rows(
        &workspace.document.as_ref().unwrap().snapshot,
        arcforge_core::Level::Ultimate,
    );
    assert!(
        rows.contains(&("Can also open as", "RAR archive at byte 4,096".to_owned())),
        "{rows:?}"
    );
    assert!(workspace.toolbar_state().can_open_as);
    let menu = workspace.open_as_menu();
    let [
        crate::MenuEntry::Item {
            title,
            enabled: true,
            command,
            ..
        },
    ] = menu.as_slice()
    else {
        panic!("{menu:?}");
    };
    assert_eq!(title, "Open as RAR");
    assert_eq!(
        *command,
        crate::MenuCommand::Workspace(WorkspaceCommand::OpenAsInterpretation("rar@4096".into()))
    );

    // File > Open As asks with the same buttons.
    workspace.dispatch_command(WorkspaceCommand::OpenAs, &context);
    let alert = workspace.open_failure_alert().expect("Open As asks");
    assert_eq!(alert.question, "Open “fixture.zip” another way?");
    assert!(
        alert.detail.contains("RAR archive at byte 4,096"),
        "{}",
        alert.detail
    );
    assert_eq!(labels(&alert), ["Open as RAR"]);
    let Some(Pending::Ask(offer)) = workspace.open_failure.take() else {
        panic!("Open As is offered");
    };
    workspace.answer_open_failure(&offer, Some(offer.actions(true, true).remove(0)), &context);
    finish_job(&mut workspace);
    assert_eq!(current_interpretation(&workspace), "rar@4096");
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.entries.len(),
        1
    );

    // The Info card's item opens the other one at once.
    workspace.dispatch_command(
        WorkspaceCommand::OpenAsInterpretation(zip_id.clone()),
        &context,
    );
    finish_job(&mut workspace);
    assert_eq!(current_interpretation(&workspace), zip_id);
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);

    // An answer after another archive opened leaves that archive alone.
    workspace.dispatch_command(WorkspaceCommand::OpenAs, &context);
    let Some(Pending::Ask(offer)) = workspace.open_failure.take() else {
        panic!("Open As is offered");
    };
    let other = Fixture::new(b"entry.txt");
    workspace.open(other.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.answer_open_failure(
        &offer,
        Some(offer.actions(false, false).remove(0)),
        &context,
    );
    assert_eq!(
        workspace.status,
        "“fixture.zip” was not opened again: another archive was opened."
    );
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        other.path
    );
    // A ZIP that starts its file has no other reading.
    assert!(!workspace.toolbar_state().can_open_as);
    assert!(workspace.open_as_menu().is_empty());
}

/// A secondary click on the Info card of a file that can be read another
/// way shows Open As as a native context menu (#53).
#[test]
fn the_info_card_menu_offers_the_other_interpretations() {
    let context = egui::Context::default();
    let scratch = Fixture::new(b"entry.txt");
    let (bytes, _) = program_with_rar_and_zip(&scratch);
    let (_fixture, mut workspace, _) = failed_open(&bytes, None, &context);
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("Open As is offered");
    };
    workspace.answer_open_failure(
        &failed,
        Some(failed.actions(false, false).remove(0)),
        &context,
    );
    finish_job(&mut workspace);
    assert_eq!(current_interpretation(&workspace), "rar@4096");
    // The Info tab, as Windows, GNOME and the macOS window with its
    // toolbar show it.
    workspace.native_toolbar_attached = true;
    workspace.native_inspector_in_titlebar = false;
    workspace.set_native_context_menus(true);
    workspace.inspector_tab = 1;
    let size = egui::vec2(1300.0, 900.0);
    let mut output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    for frame_index in 1..4 {
        output = native_workspace_frame(&context, &mut workspace, size, frame_index, vec![]);
    }
    let (row, _) = painted_text_rect(&output, "Can also open as").expect("the location row");
    click_workspace(
        &context,
        &mut workspace,
        size,
        row.center(),
        egui::PointerButton::Secondary,
        4,
    );
    let menu = workspace.take_context_menu().expect("a native menu");
    let titles: Vec<_> = menu
        .entries
        .iter()
        .filter_map(|entry| match entry {
            crate::MenuEntry::Item { title, .. } => Some(title.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(titles, ["Open as ZIP"]);
}

pub(super) fn zstd_fixture(name: &str) -> Vec<u8> {
    let hex = include_str!("../../../../tests/fixtures/zstd-dictionary.txt")
        .lines()
        .find(|line| line.split_whitespace().next() == Some(name))
        .unwrap()
        .split_whitespace()
        .nth(3)
        .unwrap();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

#[test]
fn zstd_native_dictionary_waits_for_a_choice_and_cancel_does_not_open_a_file() {
    let folder = tempfile::tempdir().unwrap();
    let archive = folder.path().join("Meeting notes.txt.zst");
    let dictionary = folder.path().join("dictionary.dict");
    let bytes = zstd_fixture("zstd/with-dictionary.zst");
    fs::write(&archive, &bytes).unwrap();
    fs::write(&dictionary, zstd_fixture("zstd/dictionary.dict")).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_desktop(Arc::new(Shown::default()));
    for attempt in 0..3 {
        workspace.open(archive.clone(), &context);
        finish_job(&mut workspace);
        let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
            panic!("a nearby dictionary is never loaded automatically");
        };
        let actions = failed.actions(true, true);
        let alert = failed.native_alert(&actions, workspace.appearance);
        assert_eq!(actions, [FailureAction::ChooseFile, FailureAction::Reveal]);
        assert_eq!(alert.default_label(), FailureAction::ChooseFile.label());
        assert!(
            alert.question.contains("Meeting notes.txt.zst"),
            "{}",
            alert.question
        );
        assert_eq!(alert.kind, crate::AlertKind::Question);
        assert!(alert.details.is_none());
        assert_eq!(
            alert.detail,
            "Choose the file for dictionary 1067990964. ArcForge uses only the file you select."
        );
        if attempt == 0 {
            crate::alert_inventory::record(&alert);
            workspace.answer_open_failure(&failed, None, &context);
            assert!(workspace.native_picker_request.is_none());
        } else {
            workspace.answer_open_failure(&failed, Some(FailureAction::ChooseFile), &context);
            assert!(matches!(
                workspace.native_picker_request.take(),
                Some(crate::NativePickerPurpose::Sidecar)
            ));
            if attempt == 2 {
                let other = folder.path().join("wrong.dict");
                fs::write(&other, zstd_fixture("zstd/other.dict")).unwrap();
                workspace.sidecar_chosen(Some(other), &context);
                finish_job(&mut workspace);
                let Some(Pending::Ask(retry)) = workspace.open_failure.take() else {
                    panic!("a different dictionary should explain the mismatch");
                };
                let again = retry.native_alert(&retry.actions(true, true), workspace.appearance);
                assert_eq!(again.kind, crate::AlertKind::Error);
                assert!(
                    again.detail.contains("wrong.dict") && again.detail.contains("1067990964"),
                    "{}",
                    again.detail
                );
                workspace.answer_open_failure(&retry, Some(FailureAction::ChooseFile), &context);
                assert!(matches!(
                    workspace.native_picker_request.take(),
                    Some(crate::NativePickerPurpose::Sidecar)
                ));
            }
            workspace.sidecar_chosen((attempt == 2).then(|| dictionary.clone()), &context);
            if attempt == 2 {
                finish_job(&mut workspace);
                assert!(workspace.document.is_some());
                break;
            }
        }
        assert!(workspace.document.is_none());
        assert!(workspace.sidecar_choice.is_none());
        assert!(
            workspace
                .sidecar_files
                .as_ref()
                .is_none_or(|(_, files)| files.is_empty())
        );
    }
    assert_eq!(fs::read(archive).unwrap(), bytes);
}

/// A wrong file chosen for a missing volume fails the open as a refused
/// choice: it is forgotten and Choose File… is offered again, so the next
/// open asks for the volume again (#84).
#[test]
fn a_wrong_file_chosen_for_a_volume_is_forgotten_after_the_failure() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"entry.txt");
    let folder = fixture.directory.join("set");
    fs::create_dir(&folder).unwrap();
    let vendored = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/rars/rar50");
    for part in [1, 3] {
        let name = format!("multivol.part{part}.rar");
        fs::copy(vendored.join(&name), folder.join(&name)).unwrap();
    }
    let first = folder.join("multivol.part1.rar");
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_desktop(Arc::new(Shown::default()));
    workspace.open(first.clone(), &context);
    finish_job(&mut workspace);
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("the missing volume is asked for");
    };
    workspace.answer_open_failure(&failed, Some(FailureAction::ChooseFile), &context);
    workspace.native_picker_request = None;
    // The third volume is not the second.
    workspace.sidecar_chosen(Some(folder.join("multivol.part3.rar")), &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_none());
    assert!(
        workspace
            .sidecar_files
            .as_ref()
            .is_none_or(|(_, files)| files.is_empty()),
        "{:?}",
        workspace.sidecar_files
    );
    let Some(Pending::Ask(refused)) = workspace.open_failure.take() else {
        panic!("the refused choice is reported");
    };
    assert!(
        refused
            .actions(true, false)
            .contains(&FailureAction::ChooseFile),
        "{:?}",
        refused.diagnosis
    );
    workspace.open_failure = None;
    workspace.open(first, &context);
    finish_job(&mut workspace);
    let alert = workspace.open_failure_alert().expect("an alert");
    assert_eq!(
        alert.question,
        "“multivol.part1.rar” needs its volume 2, which is missing."
    );
}

/// A volume set whose second volume is elsewhere asks for it by name; Choose
/// File… opens the platform's open panel, and the file chosen there opens
/// the set (#84).
#[test]
fn a_missing_volume_is_chosen_in_the_open_panel_and_the_set_opens() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"entry.txt");
    let folder = fixture.directory.join("set");
    let elsewhere = fixture.directory.join("elsewhere");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&elsewhere).unwrap();
    let vendored = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/rars/rar50");
    for part in [1, 3] {
        let name = format!("multivol.part{part}.rar");
        fs::copy(vendored.join(&name), folder.join(&name)).unwrap();
    }
    let moved = elsewhere.join("second.bin");
    fs::copy(vendored.join("multivol.part2.rar"), &moved).unwrap();
    let first = folder.join("multivol.part1.rar");

    let mut workspace = ArchiveWorkspace::default();
    workspace.set_desktop(Arc::new(Shown::default()));
    workspace.open(first.clone(), &context);
    finish_job(&mut workspace);
    let alert = workspace.open_failure_alert().expect("an alert");
    assert_eq!(
        alert.question,
        "“multivol.part1.rar” needs its volume 2, which is missing."
    );
    assert!(
        alert.detail.contains("“multivol.part2.rar”"),
        "{}",
        alert.detail
    );
    assert_eq!(
        labels(&alert),
        [
            FailureAction::ChooseFile.label(),
            FailureAction::Reveal.label()
        ]
    );

    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("Choose File… is offered");
    };
    workspace.answer_open_failure(&failed, Some(FailureAction::ChooseFile), &context);
    assert_eq!(
        workspace.native_picker_request,
        Some(crate::NativePickerPurpose::Sidecar)
    );
    let choice = workspace
        .sidecar_choice
        .clone()
        .expect("what the panel is for");
    assert_eq!(
        choice.panel_title(),
        "Choose “multivol.part2.rar”, volume 2 of “multivol.part1.rar”"
    );
    // The file is given under the name as the file system has it.
    assert_eq!(choice.native, "multivol.part2.rar");
    assert_eq!(choice.path.parent(), Some(folder.as_path()));

    // Cancelling the panel leaves the window empty.
    workspace.native_picker_request = None;
    workspace.sidecar_chosen(None, &context);
    assert!(workspace.document.is_none() && workspace.current.is_none());
    assert_eq!(
        workspace.status,
        "“multivol.part1.rar” was not opened: no file was chosen."
    );

    // Choosing the file opens the set with it.
    workspace.sidecar_choice = Some(choice);
    workspace.sidecar_chosen(Some(moved.clone()), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().expect("the set opened");
    assert_eq!(document.snapshot.entries.len(), 1);
    let properties = arcforge_core::archive::archive_properties(
        &document.snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(properties.volume_count, Some(3));
    assert!(
        document
            .snapshot
            .warnings
            .iter()
            .any(|warning| warning.contains("it is a volume set")),
        "{:?}",
        document.snapshot.warnings
    );
    let state = workspace.toolbar_state();
    assert!(state.can_extract_all);
    assert!(!state.can_delete && !state.can_rename && !state.can_save_as);
}

/// Open `path` in a new workspace that can show files, and return the
/// workspace and the alert it asks.
fn open_failing(path: &Path, context: &egui::Context) -> (ArchiveWorkspace, crate::NativeAlert) {
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_desktop(Arc::new(Shown::default()));
    workspace.set_applications(Arc::new(Apps::default()));
    workspace.open(path.to_owned(), context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_none(), "{}", path.display());
    let alert = workspace
        .open_failure_alert()
        .unwrap_or_else(|| panic!("an alert for {}", path.display()));
    (workspace, alert)
}

fn file_names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The split ZIP sets that Info-ZIP and zip4j wrote
/// (`tests/fixtures/split-zip-sets.hex`), in `folder`: each file is its
/// name, then its bytes as raw DEFLATE in hexadecimal.
fn split_zip_sets(folder: &Path) {
    use std::io::Read as _;
    let text = include_str!("../../../../tests/fixtures/split-zip-sets.hex");
    let mut files: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if line.contains('.') {
            files.push((line.to_owned(), String::new()));
        } else if let Some((_, hex)) = files.last_mut() {
            hex.push_str(line.trim());
        }
    }
    for (name, hex) in files {
        let packed: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect();
        let mut bytes = Vec::new();
        flate2::read::DeflateDecoder::new(packed.as_slice())
            .read_to_end(&mut bytes)
            .unwrap();
        fs::write(folder.join(name), bytes).unwrap();
    }
}

/// A split ZIP opens from any of its files, read only, and a missing file
/// is asked for: Choose File… opens the platform's open panel, and the
/// file chosen there opens the set, as `--sidecar` does in the CLI (#491).
#[test]
fn a_split_zip_opens_and_a_missing_file_is_chosen_in_the_open_panel() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"entry.txt");
    let folder = fixture.directory.join("split");
    fs::create_dir(&folder).unwrap();
    split_zip_sets(&folder);
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_desktop(Arc::new(Shown::default()));
    workspace.open(folder.join("Field.z02"), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().expect("the set opened");
    assert_eq!(document.snapshot.entries.len(), 28);
    let state = workspace.toolbar_state();
    assert!(state.can_extract_all);
    assert!(!state.can_delete && !state.can_rename && !state.can_save_as);

    let elsewhere = fixture.directory.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let moved = elsewhere.join("second.bin");
    fs::rename(folder.join("Field.z02"), &moved).unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_desktop(Arc::new(Shown::default()));
    workspace.open(folder.join("Field.zip"), &context);
    finish_job(&mut workspace);
    let alert = workspace.open_failure_alert().expect("an alert");
    assert_eq!(
        alert.question,
        "“Field.zip” needs its volume 2, which is missing."
    );
    assert!(alert.detail.contains("“Field.z02”"), "{}", alert.detail);
    assert_eq!(
        labels(&alert),
        [
            FailureAction::ChooseFile.label(),
            FailureAction::Reveal.label()
        ]
    );
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("Choose File… is offered");
    };
    workspace.answer_open_failure(&failed, Some(FailureAction::ChooseFile), &context);
    assert_eq!(
        workspace.native_picker_request,
        Some(crate::NativePickerPurpose::Sidecar)
    );
    let choice = workspace
        .sidecar_choice
        .clone()
        .expect("what the panel is for");
    assert_eq!(
        choice.panel_title(),
        "Choose “Field.z02”, volume 2 of “Field.zip”"
    );
    workspace.native_picker_request = None;
    workspace.sidecar_chosen(Some(moved), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().expect("the set opened");
    assert_eq!(document.snapshot.entries.len(), 28);
}

/// Info lists a split ZIP's files one to a line, none cut short, and gives
/// the reason saving is off once, with the other unavailable operations
/// (#491). The core's tests check each line's text.
#[test]
fn split_zip_info_lists_each_file_on_its_own_line_and_the_reason_once() {
    fn texts(shape: &egui::epaint::Shape, found: &mut Vec<(String, bool, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(text) => found.push((
                text.galley.job.text.clone(),
                text.galley.elided,
                text.galley.rect.translate(text.pos.to_vec2()),
            )),
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    texts(shape, found);
                }
            }
            _ => {}
        }
    }

    let context = egui::Context::default();
    let fixture = Fixture::new(b"entry.txt");
    let folder = fixture.directory.join("split");
    fs::create_dir(&folder).unwrap();
    split_zip_sets(&folder);
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_desktop(Arc::new(Shown::default()));
    workspace.open(folder.join("Field.z01"), &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().expect("the set opened");
    let files = document
        .properties
        .format_details
        .iter()
        .find(|detail| detail.label == "Volume files")
        .expect("the files are listed");
    assert_eq!(files.items.len(), 3);
    for (number, part) in ["Field.z01", "Field.z02", "Field.zip"].iter().enumerate() {
        let item = &files.items[number];
        assert!(
            item.starts_with(&format!("{}. {part}, ", number + 1)),
            "{item}"
        );
    }
    let reason = document
        .snapshot
        .capabilities()
        .read_only
        .clone()
        .expect("a split ZIP is read only");
    assert_eq!(
        unavailable_reasons(document.snapshot.capabilities())
            .iter()
            .filter(|listed| **listed == reason)
            .count(),
        1
    );

    workspace.native_toolbar_attached = true;
    workspace.native_inspector_in_titlebar = false;
    workspace.show_inspector = true;
    workspace.inspector_tab = 1;
    let size = egui::vec2(1280.0, 800.0);
    let mut output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    for frame_index in 1..4 {
        output = native_workspace_frame(&context, &mut workspace, size, frame_index, vec![]);
    }
    let mut painted = Vec::new();
    for shape in &output.shapes {
        texts(&shape.shape, &mut painted);
    }
    // Each file is a line of its own, shown whole, under the one before.
    let mut above = f32::NEG_INFINITY;
    for item in &files.items {
        let (_, elided, rect) = painted
            .iter()
            .find(|(text, _, _)| text.replace('\u{a0}', " ") == *item)
            .unwrap_or_else(|| panic!("{item} is a line of its own"));
        assert!(!elided, "{item} is cut short");
        assert!(rect.top() >= above, "{item} is under the file before");
        above = rect.bottom() - 1.0;
    }
    let shown = painted
        .iter()
        .filter(|(text, _, _)| *text == reason)
        .count();
    assert_eq!(shown, 1, "the reason saving is off is shown once");
}

/// A split ZIP whose files are swapped is a damaged split ZIP, from any of
/// its files, and Scan for Entries is not offered for one file of it. A
/// ZIP whose end record names another disk, without the set's other files
/// to read, says it is a split ZIP's file and offers only Show in Finder,
/// as the CLI's exit codes 9 and 7 do (#491).
#[test]
fn a_damaged_or_lone_split_zip_file_says_what_it_is_and_offers_only_show() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"entry.txt");
    let folder = fixture.directory.join("split");
    fs::create_dir(&folder).unwrap();
    split_zip_sets(&folder);
    let (first, second) = (folder.join("Field.z01"), folder.join("Field.z02"));
    let swapped = folder.join("swapped");
    fs::rename(&first, &swapped).unwrap();
    fs::rename(&second, &first).unwrap();
    fs::rename(&swapped, &second).unwrap();
    for name in ["Field.z01", "Field.z02", "Field.zip"] {
        let (_, alert) = open_failing(&folder.join(name), &context);
        assert_eq!(alert.question, format!("“{name}” is damaged."));
        assert!(
            alert
                .detail
                .starts_with("This split ZIP archive cannot be read: "),
            "{}",
            alert.detail
        );
        assert_eq!(labels(&alert), [FailureAction::Reveal.label()], "{name}");
        assert!(!alert.loses_data);
    }

    let mut bytes = stored_zip_entries(&[(b"a.txt", b"first"), (b"b.txt", b"second")]);
    let end = bytes
        .windows(4)
        .rposition(|window| window == b"PK\x05\x06")
        .unwrap();
    bytes[end + 6] = 3;
    fs::write(folder.join("Disk.zip"), &bytes).unwrap();
    let (_, alert) = open_failing(&folder.join("Disk.zip"), &context);
    assert_eq!(
        alert.question,
        "“Disk.zip” is part of a split ZIP archive, which ArcForge opens only from its own files in a folder."
    );
    assert!(
        alert.detail.contains("open any of them there"),
        "{}",
        alert.detail
    );
    assert_eq!(labels(&alert), [FailureAction::Reveal.label()]);
    assert!(!alert.loses_data);
}

/// The sets with recovery volumes that RAR 6.24 wrote, in `folder`.
pub(super) fn recovery_sets(folder: &Path) {
    let text = include_str!("../../../../tests/fixtures/rar-recovery-volumes.hex");
    let mut files: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if line.contains('.') {
            files.push((line.to_owned(), String::new()));
        } else if let Some((_, hex)) = files.last_mut() {
            hex.push_str(line.trim());
        }
    }
    for (name, hex) in files {
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect();
        fs::write(folder.join(name), bytes).unwrap();
    }
}

/// A RAR recovery volume says it is one and offers Rebuild Volumes… and
/// Show in Finder; a set missing a volume still asks for it with Choose
/// File…, and offers Rebuild Volumes… once recovery volumes of the set sit
/// beside it, as the CLI exits 7 and 17 (#83, #84).
#[test]
fn a_recovery_volume_says_what_it_is_and_a_missing_volume_is_still_asked_for() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"entry.txt");
    let folder = fixture.directory.join("set");
    fs::create_dir(&folder).unwrap();
    recovery_sets(&folder);
    for name in ["rev3.part1.rev", "rev5.part2.rev"] {
        let (_, alert) = open_failing(&folder.join(name), &context);
        assert_eq!(
            alert.question,
            format!("“{name}” is a RAR recovery volume, not an archive.")
        );
        assert!(!alert.detail.contains("(#83)"), "{}", alert.detail);
        // Windows writes the command in sentence case.
        assert!(
            alert
                .detail
                .contains(&format!("choose {}", FailureAction::RebuildVolumes.label())),
            "{}",
            alert.detail
        );
        assert_eq!(
            labels(&alert),
            [
                FailureAction::RebuildVolumes.label(),
                FailureAction::Reveal.label()
            ],
            "{name}"
        );
    }
    fs::remove_file(folder.join("rev5.part2.rar")).unwrap();
    let (_, alert) = open_failing(&folder.join("rev5.part1.rar"), &context);
    assert_eq!(
        alert.question,
        "“rev5.part1.rar” needs its volume 2, which is missing."
    );
    assert!(
        alert.detail.contains("“rev5.part2.rar”"),
        "{}",
        alert.detail
    );
    assert!(
        alert
            .detail
            .contains("Recovery volumes of the set are beside it"),
        "{}",
        alert.detail
    );
    assert_eq!(
        labels(&alert),
        [
            FailureAction::ChooseFile.label(),
            FailureAction::RebuildVolumes.label()
        ]
    );
    assert!(!folder.join("rev5.part2.rar").exists());

    // Without its recovery volumes the set only asks for the volume.
    for name in ["rev5.part1.rev", "rev5.part2.rev"] {
        fs::remove_file(folder.join(name)).unwrap();
    }
    let (_, alert) = open_failing(&folder.join("rev5.part1.rar"), &context);
    assert_eq!(
        labels(&alert),
        [
            FailureAction::ChooseFile.label(),
            FailureAction::Reveal.label()
        ]
    );
    assert!(
        !alert.detail.contains("Recovery volumes"),
        "{}",
        alert.detail
    );
}

/// The alert for one volume of a RAR set read from inside another file,
/// which the CLI reports for `--inner` with exit code 7. The desktop opens
/// an entry as an archive only with the nested documents of #54, so the
/// failure is given here as the worker would report it.
#[test]
fn a_volume_inside_another_file_says_a_set_opens_from_its_own_files() {
    use arcforge_core::archive::{ArchiveError, UnsupportedLayout};
    let path = Path::new("multivol.part1.rar");
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_desktop(Arc::new(Shown::default()));
    workspace.set_applications(Arc::new(Apps::default()));
    workspace.open_failure = Some(Pending::Ask(Box::new(
        crate::open_failure::OpenFailed::new(
            path,
            &ArchiveError::UnsupportedLayout(UnsupportedLayout::EnclosedRarVolume),
        ),
    )));
    let alert = workspace.open_failure_alert().expect("an alert");
    assert_eq!(
        alert.question,
        "“multivol.part1.rar” holds one volume of a RAR volume set."
    );
    assert!(
        alert.detail.contains("Extract the volumes into one folder"),
        "{}",
        alert.detail
    );
    assert_eq!(labels(&alert), [FailureAction::Reveal.label()]);
}

/// A file that changed while it was read, such as one another application
/// is still writing, says so and offers to show it, not Scan for Entries:
/// its bytes, a ZIP here, are not damaged.
#[test]
fn a_file_that_changed_while_it_was_read_says_so_and_not_that_it_is_damaged() {
    use arcforge_core::archive::ArchiveError;
    let fixture = Fixture::new(b"entry.txt");
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_desktop(Arc::new(Shown::default()));
    workspace.set_applications(Arc::new(Apps::default()));
    workspace.open_failure = Some(Pending::Ask(Box::new(
        crate::open_failure::OpenFailed::new(&fixture.path, &ArchiveError::SourceChanged),
    )));
    let alert = workspace.open_failure_alert().expect("an alert");
    assert_eq!(
        alert.question,
        "“fixture.zip” changed while ArcForge was reading it."
    );
    assert_eq!(
        alert.detail,
        "Another application may still be writing it, as a download or a copy does. Open it again when it has finished changing."
    );
    assert_eq!(labels(&alert), [FailureAction::Reveal.label()]);
    assert_eq!(alert.kind, crate::lifecycle::AlertKind::Error);
    assert_eq!(
        alert.details.as_deref(),
        Some(ArchiveError::SourceChanged.to_string().as_str())
    );
}

/// The file `name` of the corpus of everyday archives.
fn everyday(name: &str) -> Vec<u8> {
    use std::io::Read as _;
    let hex = include_str!("../../../../tests/fixtures/everyday-corpus.txt")
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
        .unwrap();
    let packed: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    let mut bytes = Vec::new();
    flate2::read::ZlibDecoder::new(&packed[..])
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

/// A WIM that was made against another one: `name` in its own folder, and that
/// other one elsewhere.
fn delta_wim(fixture: &Fixture, name: &str) -> (PathBuf, PathBuf) {
    let archive = fixture.directory.join(name);
    fs::write(&archive, everyday("delta.wim")).unwrap();
    let elsewhere = fixture.directory.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let base = elsewhere.join("Last year.wim");
    fs::write(&base, everyday("base.wim")).unwrap();
    (archive, base)
}

fn opened_delta(archive: &Path, context: &egui::Context) -> ArchiveWorkspace {
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_desktop(Arc::new(Shown::default()));
    workspace.open(archive.to_owned(), context);
    finish_job(&mut workspace);
    workspace.set_view(ViewMode::FlatList, context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    workspace
}

fn take_offer(workspace: &mut ArchiveWorkspace) -> Box<crate::open_failure::OpenFailed> {
    match workspace.open_failure.take() {
        Some(Pending::Ask(offer)) => offer,
        _ => panic!("the choice is offered"),
    }
}

/// The WIM opens without the one that it is based on. The user is asked for that
/// one, and what is chosen is read, whatever is wrong with the first choice (#1139).
#[test]
fn the_base_of_a_wim_is_offered_when_it_opens_and_a_wrong_one_is_named() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"entry.txt");
    let (archive, base) = delta_wim(&fixture, "New.wim");
    let mut workspace = opened_delta(&archive, &context);
    let alert = workspace.open_failure_alert().expect("an alert");
    assert_eq!(alert.question, "The data of 2 files is not in “New.wim”.");
    assert_eq!(
        alert.detail,
        "It was made against another WIM and has only what is new. It does not name that WIM. Choose it to preview and extract them. If you cancel, the archive stays open without them, and you can choose the WIM later in Info."
    );
    assert_eq!(alert.kind, crate::AlertKind::Question);
    assert_eq!(labels(&alert), [FailureAction::ChooseFile.label()]);
    crate::alert_inventory::record(&alert);
    select_entry(&mut workspace, "kept.txt");

    let choose = |workspace: &mut ArchiveWorkspace, file: &Path| {
        let offer = take_offer(workspace);
        workspace.answer_open_failure(&offer, Some(FailureAction::ChooseFile), &context);
        assert_eq!(
            workspace.native_picker_request.take(),
            Some(crate::NativePickerPurpose::Sidecar)
        );
        let choice = workspace.sidecar_choice.as_ref().unwrap();
        assert_eq!(
            choice.panel_title(),
            "Choose the WIM that “New.wim” is based on"
        );
        workspace.sidecar_chosen(Some(file.to_owned()), &context);
        finish_job(workspace);
    };
    let without = workspace.document.clone().unwrap();
    // The archive itself has nothing that it lacks, and the other is no WIM.
    for (wrong, reason) in [
        (&fixture.path, "fixture.zip” is not a WIM file"),
        (&archive, "It is a file the archive was already read from"),
    ] {
        choose(&mut workspace, wrong);
        assert!(Arc::ptr_eq(&without, workspace.document.as_ref().unwrap()));
        assert!(workspace.sidecar_files.is_none());
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let alert = workspace.open_failure_alert().expect("the choice again");
        assert_eq!(
            alert.question,
            "The chosen file is not the one that “New.wim” is based on."
        );
        assert!(alert.detail.contains(reason), "{}", alert.detail);
        assert_eq!(alert.kind, crate::AlertKind::Error);
        assert_eq!(labels(&alert), [FailureAction::ChooseFile.label()]);
    }

    choose(&mut workspace, &base);
    assert!(workspace.open_failure.is_none());
    let document = workspace.document.clone().unwrap();
    assert!(document.snapshot.missing_source().is_none());
    let facts = &document.properties.format_details;
    let based_on = facts.iter().find(|fact| fact.label == "Based on").unwrap();
    assert_eq!(based_on.items, [base.to_string_lossy()]);
    let kept = workspace.selected.expect("the same file is selected");
    assert_eq!(document.entry(kept).unwrap().name.display, "kept.txt");
    workspace.preview_requested(&context);
    finish_job(&mut workspace);
    let preview = &workspace.preview.as_ref().expect("a preview").preview;
    assert_eq!(*preview.bytes, b"kept\n".repeat(40));

    // A change of the file that is read from is noticed like one of the archive.
    fs::write(&base, b"something else").unwrap();
    workspace.dispatch_command(crate::WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    assert!(workspace.source_changed, "{}", workspace.status);
}

/// Who opens the archive without its base is not asked at the next open. Info and
/// the preview still offer the choice.
#[test]
fn a_wim_that_is_left_without_its_base_does_not_ask_again() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"entry.txt");
    let (archive, base) = delta_wim(&fixture, "Left.wim");
    let mut workspace = opened_delta(&archive, &context);
    let offer = take_offer(&mut workspace);
    workspace.answer_open_failure(&offer, None, &context);
    assert!(workspace.native_picker_request.is_none());
    assert!(workspace.document.is_some());

    let mut workspace = opened_delta(&archive, &context);
    assert!(workspace.open_failure.is_none(), "asked once is enough");
    assert!(workspace.can_choose_missing_source());
    select_entry(&mut workspace, "new.txt");
    let new = workspace.selected.unwrap();
    assert!(!workspace.choose_entry_source(new));
    select_entry(&mut workspace, "kept.txt");
    let kept = workspace.selected.unwrap();
    workspace.open_file_in(kept, crate::open_file::OpenTarget::DefaultApp, &context);
    assert_eq!(
        workspace.native_picker_request.take(),
        Some(crate::NativePickerPurpose::Sidecar)
    );
    workspace.sidecar_chosen(None, &context);
    assert!(workspace.document.is_some());
    // As the button in Info does.
    workspace.choose_missing_source();
    assert!(workspace.native_picker_request.take().is_some());
    workspace.sidecar_chosen(Some(base.clone()), &context);
    finish_job(&mut workspace);
    assert!(!workspace.can_choose_missing_source());

    // For the preview of one file.
    let mut workspace = opened_delta(&archive, &context);
    select_entry(&mut workspace, "kept.txt");
    workspace.preview_requested(&context);
    assert!(workspace.native_picker_request.take().is_some());
    workspace.sidecar_chosen(Some(base), &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!workspace.can_choose_missing_source());
    assert_eq!(workspace.selected, Some(kept));
    let document = workspace.document.as_ref().unwrap();
    assert!(document.snapshot.warnings.is_empty());

    // A WIM with all its data asks for nothing.
    let whole = fixture.directory.join("Whole.wim");
    fs::write(&whole, everyday("base.wim")).unwrap();
    let workspace = opened_delta(&whole, &context);
    assert!(workspace.open_failure.is_none());
}

/// A numbered byte split missing a part asks for it by name, as the CLI
/// exits 17; Choose File… opens the platform's open panel for that part,
/// and the file chosen there opens the joined archive (#84).
#[test]
fn a_missing_part_of_a_byte_split_is_chosen_in_the_open_panel() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"entry.txt");
    let folder = fixture.directory.join("split");
    let elsewhere = fixture.directory.join("elsewhere");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&elsewhere).unwrap();
    let mut state = 0x1234_5679_u32;
    let noise: Vec<u8> = (0..30_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    let bytes = stored_zip_entries(&[(b"payload.bin", &noise), (b"note.txt", b"kept")]);
    let parts: Vec<PathBuf> = bytes
        .chunks(bytes.len().div_ceil(3))
        .enumerate()
        .map(|(index, chunk)| {
            let path = folder.join(format!("Notes.zip.{:03}", index + 1));
            fs::write(&path, chunk).unwrap();
            path
        })
        .collect();
    let moved = elsewhere.join("second.bin");
    fs::rename(&parts[1], &moved).unwrap();

    let (mut workspace, alert) = open_failing(&parts[0], &context);
    assert_eq!(
        alert.question,
        "“Notes.zip.001” needs its volume 2, which is missing."
    );
    assert!(alert.detail.contains("“Notes.zip.002”"), "{}", alert.detail);
    assert_eq!(
        labels(&alert),
        [
            FailureAction::ChooseFile.label(),
            FailureAction::Reveal.label()
        ]
    );
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("Choose File… is offered");
    };
    workspace.answer_open_failure(&failed, Some(FailureAction::ChooseFile), &context);
    assert_eq!(
        workspace.native_picker_request,
        Some(crate::NativePickerPurpose::Sidecar)
    );
    let choice = workspace.sidecar_choice.clone().expect("the panel's part");
    assert_eq!(choice.native, "Notes.zip.002");
    assert_eq!(choice.path.parent(), Some(folder.as_path()));
    workspace.native_picker_request = None;
    workspace.sidecar_chosen(Some(moved), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().expect("the split opened");
    let names: Vec<_> = document
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert_eq!(names, ["payload.bin", "note.txt"]);
    assert_eq!(file_names(&folder), ["Notes.zip.001", "Notes.zip.003"]);
}

/// A file whose decoder needs more memory than is available asks once,
/// naming the amount, and offers Open Anyway; a bound the user set does
/// not offer it.
#[test]
fn a_file_that_needs_more_memory_than_is_available_offers_open_anyway() {
    use arcforge_core::archive::{MemoryLimit, OpenDiagnosis, OpenFailure};
    const GIB: u64 = 1024 * 1024 * 1024;
    let failed = |limit| crate::open_failure::OpenFailed {
        path: PathBuf::from("long.txt.zst"),
        diagnosis: OpenDiagnosis {
            failure: OpenFailure::MemoryNeeded {
                needed: 2 * GIB,
                limit,
            },
            technical: "decoding needs 2 GiB of memory, and 1 GiB is available now".into(),
            hint: None,
        },
        generation: 0,
        open_as: None,
        reopen: false,
        recovery_volumes_beside: false,
        password: None,
        password_source: None,
        nested: None,
        refused: None,
        rejected_choice: false,
        without_data: None,
        offer: Default::default(),
    };
    let available = failed(MemoryLimit::Available { bytes: GIB });
    let actions = available.actions(true, false);
    assert_eq!(actions, [FailureAction::OpenAnyway, FailureAction::Reveal]);
    let alert = available.native_alert(&actions, arcforge_core::settings::Appearance::System);
    assert_eq!(
        alert.question,
        "“long.txt.zst” needs 2 GiB of memory to open."
    );
    assert!(
        alert.detail.contains("needs 2 GiB of memory")
            && alert.detail.contains("1 GiB is available now"),
        "{}",
        alert.detail
    );
    assert_eq!(alert.kind, crate::lifecycle::AlertKind::Warning);
    let allowed = failed(MemoryLimit::Allowed { bytes: GIB });
    assert_eq!(allowed.actions(true, false), [FailureAction::Reveal]);
    // Memory that could not be measured is not taken as plenty: the
    // alert offers Open Anyway as it does when too little is available.
    let unmeasured = failed(MemoryLimit::Unmeasured {
        bytes: 256 * 1024 * 1024,
    });
    assert_eq!(
        unmeasured.actions(true, false),
        [FailureAction::OpenAnyway, FailureAction::Reveal]
    );
}

/// Open Anyway opens the file again with the password the failed open was
/// given, and lets that open's decoders take the amount named; the
/// agreement goes with the open, not with the process.
#[test]
fn open_anyway_keeps_the_password_and_agrees_to_the_amount_for_that_open() {
    use arcforge_core::archive::{ArchivePassword, MemoryLimit, OpenDiagnosis, OpenFailure};
    const GIB: u64 = 1024 * 1024 * 1024;
    let context = egui::Context::default();
    let (worker, incoming, _outgoing) = Worker::test_channels();
    let mut workspace = ArchiveWorkspace {
        worker: Some(worker),
        generation: 4,
        ..Default::default()
    };
    let failed = crate::open_failure::OpenFailed {
        path: PathBuf::from("locked.7z"),
        diagnosis: OpenDiagnosis {
            failure: OpenFailure::MemoryNeeded {
                needed: 2 * GIB,
                limit: MemoryLimit::Available { bytes: GIB },
            },
            technical: String::new(),
            hint: None,
        },
        generation: 4,
        open_as: None,
        reopen: false,
        recovery_volumes_beside: false,
        password: ArchivePassword::new("secret".into()),
        password_source: Some(crate::password_prompt::Source::Typed { remember: true }),
        nested: None,
        refused: None,
        rejected_choice: false,
        without_data: None,
        offer: Default::default(),
    };
    workspace.answer_open_failure(&failed, Some(FailureAction::OpenAnyway), &context);
    let request = incoming.try_recv().expect("the open is repeated");
    let Task::Open {
        path,
        password,
        memory,
        ..
    } = request.task
    else {
        panic!("Open Anyway opens the file again");
    };
    assert_eq!(path, PathBuf::from("locked.7z"));
    assert!(password.is_some_and(|password| password.matches(b"secret")));
    assert_eq!(memory, Some(2 * GIB));
    // The typed password is remembered when that open succeeds.
    let attempt = workspace
        .password_open
        .as_ref()
        .expect("the attempt is kept");
    assert_eq!(
        attempt.source,
        crate::password_prompt::Source::Typed { remember: true }
    );
}

#[test]
fn windows_replacement_failures_and_cancel_keep_the_current_archive_and_selection() {
    let context = egui::Context::default();
    let original = Fixture::new(b"Keep.txt");
    let mut workspace = opened_workspace(&original, &context);
    workspace.windows_workspace = true;
    workspace.set_desktop(Arc::new(Shown::default()));
    workspace.query = "Keep".into();
    workspace.filter(&context);
    finish_job(&mut workspace);
    select_entry(&mut workspace, "Keep.txt");
    let selected = workspace.selected.expect("selected member");
    let token = workspace.document_token;
    let document = workspace.document.clone().unwrap();
    let incomplete_path = original.directory.join("Incomplete.zip");
    fs::write(&incomplete_path, incomplete()).unwrap();
    let unknown = original.directory.join("Unknown.dat");
    fs::write(&unknown, [165; 32]).unwrap();
    for path in [
        original.directory.join("Absent.zip"),
        unknown,
        incomplete_path.clone(),
    ] {
        workspace.open(path, &context);
        finish_job(&mut workspace);
        if let Some(Pending::Ask(failed)) = workspace.open_failure.take() {
            workspace.answer_open_failure(&failed, None, &context);
        }
        assert!(
            workspace
                .document
                .as_ref()
                .is_some_and(|doc| Arc::ptr_eq(doc, &document))
        );
        assert_eq!(workspace.document_token, token);
        assert_eq!(workspace.selected, Some(selected));
        assert_eq!(workspace.applied_query, "Keep");
        assert_eq!(workspace.rows.len(), 1);
    }
    let other = Fixture::new(b"Replacement.txt");
    workspace.open(other.path.clone(), &context);
    workspace.cancel();
    assert_eq!(workspace.selected, Some(selected));
    assert_eq!(workspace.document_token, token);
    workspace.open(incomplete_path, &context);
    finish_job(&mut workspace);
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("scan should still be available")
    };
    workspace.answer_open_failure(&failed, Some(FailureAction::ScanEntries), &context);
    finish_job(&mut workspace);
    let recovered = workspace.document.as_ref().unwrap();
    assert_eq!(recovered.snapshot.capabilities().format.id, "zip-recovered");
    assert_ne!(workspace.document_token, token);
    assert!(workspace.selected.is_none());
    assert!(workspace.query.is_empty());
    assert_eq!(workspace.rows.len(), 2);
}

#[test]
fn windows_replacement_commits_only_the_latest_successful_open() {
    let context = egui::Context::default();
    let original = Fixture::new(b"Keep.txt");
    let other = Fixture::new(b"Other.txt");
    let mut workspace = opened_workspace(&original, &context);
    workspace.windows_workspace = true;
    select_entry(&mut workspace, "Keep.txt");
    let token = workspace.document_token;
    workspace.open(other.path.clone(), &context);
    assert!(!workspace.toolbar_state().can_extract_selected);
    workspace.open(original.directory.join("Missing.zip"), &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        original.path
    );
    assert_eq!(workspace.document_token, token);
    assert!(workspace.selected.is_some());
    workspace.open(other.path.clone(), &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        other.path
    );
    assert_ne!(workspace.document_token, token);
    assert!(workspace.selected.is_none());
    assert_eq!(workspace.selection_count(), 0);
}

#[test]
fn windows_unreadable_archive_offers_retry_choose_and_path_specific_removal() {
    let context = egui::Context::default();
    let original = Fixture::new(b"Keep.txt");
    let mut workspace = opened_workspace(&original, &context);
    workspace.windows_workspace = true;
    workspace.set_desktop(Arc::new(Shown::default()));
    let missing = original.directory.join("South").join("fixture.zip");
    workspace.recent_archives.push(missing.clone());
    select_entry(&mut workspace, "Keep.txt");
    for label in ["Remove from recents", "Choose file…", "Retry"] {
        workspace.open(missing.clone(), &context);
        finish_job(&mut workspace);
        let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
            panic!("missing diagnostic");
        };
        let actions = workspace.failure_actions(&failed);
        assert_eq!(
            actions
                .iter()
                .any(|action| action.label() == "Remove from recents"),
            label == "Remove from recents"
        );
        let action = actions
            .into_iter()
            .find(|action| action.label() == label)
            .expect("recovery action");
        if label == "Retry" {
            fs::create_dir(missing.parent().unwrap()).unwrap();
            fs::write(&missing, stored_zip(b"Restored.txt", b"now readable")).unwrap();
        }
        workspace.answer_open_failure(&failed, Some(action), &context);
        if label == "Retry" {
            finish_job(&mut workspace);
            assert_eq!(
                workspace.document.as_ref().unwrap().snapshot.path(),
                missing
            );
            assert!(workspace.selected.is_none());
        } else {
            assert!(workspace.selected.is_some());
            assert!(workspace.recent_archives.contains(&original.path));
            assert!(!workspace.recent_archives.contains(&missing));
            if label == "Choose file…" {
                assert!(matches!(
                    workspace.native_picker_request.take(),
                    Some(NativePickerPurpose::OpenArchive)
                ));
            }
        }
    }
}
