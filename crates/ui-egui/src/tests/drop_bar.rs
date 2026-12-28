//! The Drop Bar of a window without an archive (#103).

use std::sync::Mutex;

use arcforge_core::archive::preset::{CreatePreset, ExtractPreset, Preset, PresetKind};
use arcforge_core::settings::Settings;

use super::*;
use crate::drop_bar::Target;

#[derive(Debug)]
struct DiskFile(PathBuf);

impl egui::DroppedFile for DiskFile {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        panic!("desktop drops provide paths")
    }
}

fn screen() -> Option<egui::Rect> {
    Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1050.0, 680.0),
    ))
}

/// A window without an archive, with "Mail" (a new archive) and "Unpack"
/// (an extraction) in its Drop Bar, and "Other" not in it.
struct Stage {
    workspace: ArchiveWorkspace,
    context: egui::Context,
    folder: tempfile::TempDir,
    alerts: Arc<Mutex<Vec<NativeAlert>>>,
}

impl Stage {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        let mut presets = settings.presets();
        let mail = presets
            .add("Mail", Preset::Create(CreatePreset::default()))
            .unwrap();
        presets
            .add("Other", Preset::Create(CreatePreset::default()))
            .unwrap();
        let unpack = presets
            .add("Unpack", Preset::Extract(ExtractPreset::default()))
            .unwrap();
        settings.set_presets(&presets);
        settings.set_in_drop_bar(&unpack, true).unwrap();
        settings.set_in_drop_bar(&mail, true).unwrap();
        let file = folder.path().join("settings.json");
        settings.save(&file).unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace {
            repaint: Some(context.clone()),
            ..Default::default()
        };
        workspace.load_settings(file, &context);
        let alerts = Arc::new(Mutex::new(Vec::new()));
        let record = alerts.clone();
        workspace.set_native_alerts(Box::new(move |alert, _| {
            record.lock().unwrap().push(alert);
            Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
        }));
        let mut stage = Self {
            workspace,
            context,
            folder,
            alerts,
        };
        stage.frame(egui::RawInput::default());
        stage
    }

    fn frame(&mut self, input: egui::RawInput) {
        let mut output = self.context.run_ui(
            egui::RawInput {
                screen_rect: screen(),
                ..input
            },
            |ui| self.workspace.show(ui),
        );
        output.textures_delta.clear();
    }

    fn target(&self, wanted: &Target) -> egui::Rect {
        self.workspace
            .drop_bar
            .drawn()
            .into_iter()
            .find(|(target, _)| target == wanted)
            .unwrap_or_else(|| panic!("no {wanted:?} drawn"))
            .1
    }

    fn preset(&self, name: &str, kind: PresetKind) -> Target {
        let id = self
            .workspace
            .stored
            .presets()
            .items()
            .iter()
            .find(|item| item.name == name)
            .unwrap()
            .id
            .clone();
        Target::Preset { id, kind }
    }

    /// Drag `files` over the window to `at`, if the window is told where,
    /// and drop them there.
    fn drop(&mut self, files: &[PathBuf], at: Option<egui::Pos2>) {
        let hovered = files
            .iter()
            .map(|path| egui::HoveredFile {
                path: Some(path.clone()),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        self.frame(egui::RawInput {
            hovered_files: hovered.clone(),
            events: at.map(egui::Event::PointerMoved).into_iter().collect(),
            ..Default::default()
        });
        self.frame(egui::RawInput {
            dropped_files: files
                .iter()
                .map(|path| Arc::new(DiskFile(path.clone())) as egui::DroppedFileHandle)
                .collect(),
            ..Default::default()
        });
    }

    fn settle(&mut self) {
        finish_job(&mut self.workspace);
        self.workspace
            .service_native_picker(&NoNativeParent, &self.context);
        self.frame(egui::RawInput::default());
    }
}

#[test]
fn the_drop_bar_shows_test_and_the_chosen_presets_in_the_order_of_the_list() {
    let stage = Stage::new();
    let names: Vec<_> = stage
        .workspace
        .drop_bar_targets()
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    assert_eq!(names, ["Test", "Mail", "Unpack"]);
    let drawn = stage.workspace.drop_bar.drawn();
    assert_eq!(drawn.len(), 3);
    // Beside each other, and under the window's own drop area.
    assert!(drawn[0].1.max.x < drawn[1].1.min.x && drawn[1].1.max.x < drawn[2].1.min.x);

    // An edition without presets has no Drop Bar.
    let mut free = Stage::new();
    free.workspace.edition = arcforge_core::BuildVariant::Free.into();
    free.frame(egui::RawInput::default());
    assert!(free.workspace.drop_bar_targets().is_empty());
    assert!(free.workspace.drop_bar.drawn().is_empty());
}

#[test]
fn the_drop_bar_test_reports_an_intact_archive_with_only_ok() {
    let mut stage = Stage::new();
    let fixture = Fixture::new(b"guide.txt");
    let at = stage.target(&Target::Test).center();
    stage.drop(std::slice::from_ref(&fixture.path), Some(at));
    stage.settle();

    let alerts = stage.alerts.lock().unwrap();
    let [report] = alerts.as_slice() else {
        panic!("one report for a single dropped archive")
    };
    assert_eq!(report.kind, AlertKind::Information);
    assert_eq!(report.dismiss, Dismiss::Ok);
    assert!(report.actions.is_empty());
}

#[test]
fn archives_dropped_on_test_are_tested_where_they_are_and_reported_together() {
    let mut stage = Stage::new();
    let fixture = Fixture::new(b"guide.txt");
    let before = fs::read(&fixture.path).unwrap();
    let notes = stage.folder.path().join("notes.txt");
    fs::write(&notes, b"not an archive\n").unwrap();
    let at = stage.target(&Target::Test).center();
    // The same archive twice is tested once.
    stage.drop(
        &[fixture.path.clone(), notes.clone(), fixture.path.clone()],
        Some(at),
    );
    stage.settle();

    assert!(stage.workspace.document.is_none(), "nothing opened");
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
    let alerts = stage.alerts.lock().unwrap();
    let report = alerts.last().expect("one report after both tests");
    assert_eq!(alerts.len(), 1);
    assert_eq!(report.question, "1 of 2 archives did not pass the test.");
    assert!(
        report
            .detail
            .contains("Tested “fixture.zip”: the entry is intact."),
        "{}",
        report.detail
    );
    assert!(
        report.detail.contains("“notes.txt” was not tested:"),
        "{}",
        report.detail
    );
    assert_eq!(report.kind, AlertKind::Warning);
    assert_eq!(report.dismiss, Dismiss::Ok);
    assert!(report.actions.is_empty());
    drop(alerts);
    // Activity has each test.
    let tests = stage
        .workspace
        .activity
        .entries()
        .iter()
        .filter(|(_, entry)| entry.kind == arcforge_core::activity::ActivityKind::Test)
        .count();
    assert_eq!(tests, 2);
}

#[test]
fn files_dropped_on_a_creation_preset_start_a_new_archive_with_it() {
    let mut stage = Stage::new();
    let source = stage.folder.path().join("Field Notes");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("notes.txt"), b"Read me.\n").unwrap();
    let mail = stage.preset("Mail", PresetKind::Create);
    let at = stage.target(&mail).center();
    stage.drop(std::slice::from_ref(&source), Some(at));
    let creation = stage
        .workspace
        .new_archive
        .as_ref()
        .expect("New Archive started");
    assert_eq!(
        creation.preset.as_ref().map(|used| used.name.as_str()),
        Some("Mail")
    );
    assert!(stage.workspace.document.is_none());
}

#[test]
fn an_extraction_preset_takes_one_archive_and_opens_it_to_extract() {
    let mut stage = Stage::new();
    let first = Fixture::new(b"a.txt");
    let second = Fixture::new(b"b.txt");
    let unpack = stage.preset("Unpack", PresetKind::Extract);
    let at = stage.target(&unpack).center();
    stage.drop(&[first.path.clone(), second.path.clone()], Some(at));
    assert_eq!(
        stage.workspace.error.as_deref(),
        Some("Drop one archive at a time on an extraction preset.")
    );
    assert!(stage.workspace.current.is_none(), "nothing opens");

    stage.workspace.error = None;
    stage.drop(std::slice::from_ref(&first.path), Some(at));
    assert!(
        stage
            .workspace
            .opening_document
            .as_ref()
            .is_some_and(|(_, path)| *path == first.path),
        "the archive opens to be extracted"
    );
}

#[test]
fn a_drop_off_the_targets_or_without_a_position_opens_as_before() {
    for at in [None, Some(egui::pos2(20.0, 20.0))] {
        let mut stage = Stage::new();
        let fixture = Fixture::new(b"guide.txt");
        // The pointer was last over Test before the drag: a drag that
        // reports no position does not go there.
        if at.is_none() {
            let test = stage.target(&Target::Test).center();
            stage.frame(egui::RawInput {
                events: vec![egui::Event::PointerMoved(test)],
                ..Default::default()
            });
        }
        stage.drop(std::slice::from_ref(&fixture.path), at);
        finish_job(&mut stage.workspace);
        assert_eq!(
            stage
                .workspace
                .document
                .as_ref()
                .map(|document| document.snapshot.path().to_path_buf()),
            Some(fixture.path.clone()),
            "{at:?}"
        );
        assert!(stage.alerts.lock().unwrap().is_empty());
    }
}
