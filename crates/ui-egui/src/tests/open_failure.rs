//! A file that does not open says why and offers only what can work (#150).

use std::time::{Duration, Instant};

use super::*;
use crate::open_failure::{FailureAction, Pending};

/// A desktop that only records what it was asked to show.
#[derive(Default)]
struct Shown(std::sync::Mutex<Vec<PathBuf>>);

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

/// Open `bytes` as fixture.zip and return the alert it asks, if any.
fn failed_open(
    bytes: &[u8],
    desktop: Option<Arc<Shown>>,
    context: &egui::Context,
) -> (Fixture, ArchiveWorkspace, Option<crate::NativeAlert>) {
    let fixture = Fixture::new(b"entry.txt");
    fs::write(&fixture.path, bytes).unwrap();
    let mut workspace = ArchiveWorkspace::default();
    if let Some(desktop) = desktop {
        workspace.set_desktop(desktop);
    }
    workspace.open(fixture.path.clone(), context);
    finish_job(&mut workspace);
    let alert = workspace.open_failure_alert();
    (fixture, workspace, alert)
}

fn labels(alert: &crate::NativeAlert) -> Vec<&'static str> {
    alert.actions.iter().map(|action| action.label).collect()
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
    assert!(
        workspace
            .error
            .as_deref()
            .is_some_and(|error| error.contains("Technical detail: "))
    );

    let (_fixture, _, alert) = failed_open(b"%PDF-1.7\n%...", desktop(), &context);
    let alert = alert.unwrap();
    assert_eq!(
        alert.question,
        "“fixture.zip” is a PDF document, not an archive."
    );
    assert_eq!(
        labels(&alert),
        [FailureAction::OpenInDefaultApp.label(), reveal]
    );

    let (_fixture, _, alert) = failed_open(b"Rar!\x1a\x07\x01\x00more", desktop(), &context);
    let alert = alert.unwrap();
    assert_eq!(
        alert.question,
        "“fixture.zip” is a RAR archive, which ArcForge cannot open yet."
    );
    assert_eq!(
        labels(&alert),
        [FailureAction::OpenInDefaultApp.label(), reveal]
    );

    let (_fixture, _, alert) = failed_open(b"", desktop(), &context);
    let alert = alert.unwrap();
    assert_eq!(alert.question, "“fixture.zip” is empty.");
    assert_eq!(labels(&alert), [reveal]);

    // Nothing to offer without a file manager: the window says why, with
    // no alert that has only Cancel.
    let (_fixture, workspace, alert) = failed_open(b"", None, &context);
    assert!(alert.is_none());
    assert_eq!(workspace.status, "“fixture.zip” is empty.");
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
    assert!(
        workspace
            .status
            .starts_with("2 entries recovered from “fixture.zip”")
    );
    assert!(
        workspace
            .error
            .as_deref()
            .is_some_and(|error| error.contains("recovered from local headers"))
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
