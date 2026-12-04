//! The desktop opens an archive the user chose without an entry or size
//! limit, shows how far the open has come, and Stop ends it (#454).

use std::time::{Duration, Instant};

use super::*;

#[path = "../../../../tests/support/many_entries.rs"]
pub(super) mod many_entries;

use many_entries::{many_entries_name, write_many_entries};

/// Whether `status` is one of the open's progress lines.
fn reports_open_progress(status: &str) -> bool {
    [
        "Reading archive metadata… ",
        "Checking entry headers… ",
        "Verifying entry headers… ",
        "Reading names… ",
        "Copying the archive to a private file… ",
        "Preparing the list of ",
    ]
    .iter()
    .any(|start| status.starts_with(start))
}

/// Poll until the job ends, collecting each status line it showed.
fn statuses_until_done(workspace: &mut ArchiveWorkspace, limit: Duration) -> Vec<String> {
    let deadline = Instant::now() + limit;
    let mut statuses: Vec<String> = Vec::new();
    while workspace.current.is_some() {
        workspace.poll();
        if statuses.last() != Some(&workspace.status) {
            statuses.push(workspace.status.clone());
        }
        assert!(Instant::now() < deadline, "the open did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
    statuses
}

#[test]
fn an_archive_over_the_background_budget_opens_and_shows_its_progress() {
    let fixture = Fixture::new(b"unused.txt");
    let count = 100_001;
    let directory = write_many_entries(&fixture.path, count, 300).unwrap();
    let defaults = ArchiveLimits::default();
    assert!(u64::from(count) > defaults.max_entries);
    assert!(directory > defaults.max_central_directory_bytes);
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    let statuses = statuses_until_done(&mut workspace, Duration::from_secs(600));
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let document = workspace.document.as_ref().expect("the archive opened");
    assert_eq!(document.snapshot.entries.len(), count as usize);
    assert_eq!(
        document.snapshot.entries[count as usize - 1].name.display,
        many_entries_name(count - 1)
    );
    assert!(
        statuses
            .iter()
            .any(|status| status.starts_with("Reading archive metadata… ")),
        "{statuses:?}"
    );
    assert!(
        statuses
            .iter()
            .any(|status| status == &format!("Preparing the list of {count} entries…")),
        "{statuses:?}"
    );

    // Selecting a file starts no automatic preview: it would recheck more
    // than the background budget allows. Asking for it reads it.
    workspace.selected_entries = BTreeSet::from([0]);
    workspace.selected = Some(0);
    workspace.preview_selected(&context);
    assert!(workspace.current.is_none());
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    workspace.load_preview(crate::jobs::PreviewLoad::OnDemand, &context);
    finish_job_with_timeout(&mut workspace, Duration::from_secs(600));
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(workspace.preview.is_some());
}

#[test]
fn stop_ends_an_open_at_once_and_keeps_no_document() {
    let fixture = Fixture::new(b"unused.txt");
    write_many_entries(&fixture.path, 100_001, 0).unwrap();
    let small = fixture.directory.join("small.zip");
    fs::write(&small, stored_zip(b"small.txt", b"small")).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    let deadline = Instant::now() + Duration::from_secs(60);
    while !reports_open_progress(&workspace.status) {
        workspace.poll();
        assert!(workspace.current.is_some(), "the open ended before Stop");
        assert!(Instant::now() < deadline, "no progress was shown");
        std::thread::sleep(Duration::from_millis(2));
    }
    // The window shows the progress under its title while it waits.
    let output = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1100.0, 760.0),
        0,
        vec![],
    );
    assert!(painted_text_rect(&output, "Opening archive…").is_some());
    let stopped = Instant::now();
    workspace.cancel_worker();
    assert!(workspace.current.is_none());
    assert!(workspace.document.is_none());
    // The one worker takes the next open only after the canceled one has
    // returned, so this open finishing soon shows that Stop ended it.
    workspace.open(small.clone(), &context);
    finish_job_with_timeout(&mut workspace, Duration::from_secs(10));
    assert!(
        stopped.elapsed() < Duration::from_secs(10),
        "the canceled open went on for {:?}",
        stopped.elapsed()
    );
    let document = workspace
        .document
        .as_ref()
        .expect("the next archive opened");
    assert_eq!(document.snapshot.entries.len(), 1);
    // Opening wrote nothing beside the archives.
    let mut left: Vec<_> = fs::read_dir(&fixture.directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["fixture.zip", "small.zip"]);
}

#[test]
fn a_large_directory_waits_for_load_preview_and_an_asked_preview_loads_at_once() {
    // Fewer entries than an automatic preview's count limit, but a central
    // directory over its 32 MiB: each preview rechecks the whole directory.
    let fixture = Fixture::new(b"unused.txt");
    let count = 40_000;
    let directory = write_many_entries(&fixture.path, count, 900).unwrap();
    let defaults = ArchiveLimits::default();
    assert!(u64::from(count) <= defaults.max_entries);
    assert!(
        directory > defaults.max_central_directory_bytes,
        "{directory}"
    );
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    statuses_until_done(&mut workspace, Duration::from_secs(600));
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    workspace.selected_entries = BTreeSet::from([0]);
    workspace.selected = Some(0);

    // Selecting the file starts no preview that would end in a limit
    // error; the inspector offers Load Preview instead.
    workspace.preview_selected(&context);
    assert!(workspace.current.is_none());
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let document = workspace.document.clone().unwrap();
    assert!(preview_exceeds_limit(
        &document.snapshot,
        document.entry(0).unwrap()
    ));
    workspace.show_inspector = true;
    let output = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1100.0, 760.0),
        0,
        vec![],
    );
    assert!(painted_text_rect(&output, "Load Preview").is_some());

    // Load Preview reads it, bound only by the preview size limit.
    workspace.load_preview(crate::jobs::PreviewLoad::OnDemand, &context);
    finish_job_with_timeout(&mut workspace, Duration::from_secs(600));
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(workspace.preview.as_ref().unwrap().preview.entry_id, 0);

    // The Preview command is the user asking: it loads at once.
    workspace.clear_preview();
    workspace.dispatch_command(WorkspaceCommand::PreviewSelected, &context);
    assert!(workspace.current.is_some(), "the preview did not start");
    finish_job_with_timeout(&mut workspace, Duration::from_secs(600));
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(workspace.preview.as_ref().unwrap().preview.entry_id, 0);

    // So is opening the preview window.
    workspace.clear_preview();
    workspace.open_preview_window(&context);
    assert!(
        workspace.current.is_some(),
        "the window's preview did not start"
    );
    finish_job_with_timeout(&mut workspace, Duration::from_secs(600));
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(workspace.preview.as_ref().unwrap().preview.entry_id, 0);
}

/// An archive that has to be copied before it opens, such as one inside
/// other content that its provider reads only as a whole file, shows how
/// far the copy has come.
#[test]
fn a_private_copy_shows_how_far_it_has_come() {
    let sample = arcforge_core::archive::OpenProgress::bytes(
        arcforge_core::archive::OpenPhase::Copying,
        1024 * 1024,
        Some(4 * 1024 * 1024),
    );
    let status = open_progress_status(&sample);
    assert!(reports_open_progress(&status), "{status}");
    assert!(status.contains(" of "), "{status}");
}
