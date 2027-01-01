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
        "Looking for the archive… ",
        "Joining the volumes… ",
        "Reading archive metadata… ",
        "Reading entries… ",
        "Checking entry headers… ",
        "Verifying archive metadata… ",
        "Verifying entry headers… ",
        "Reading names… ",
        "Copying the archive to a private file… ",
        "Checking the password…",
        "Preparing the list… ",
        "Finalizing the list…",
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
    let count = 200_000;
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
    // The latest-progress slot can coalesce reports if the UI is late.
    // Observe the preparation sink directly for an ordered regression.
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = {
        let seen = seen.clone();
        arcforge_core::archive::OpenProgressSink::new(move |sample| {
            seen.lock().unwrap().push(sample);
        })
    };
    let prepared = jobs::PreparedDocument::with_edits_progress(
        document.source.clone(),
        Default::default(),
        &arcforge_core::archive::CancellationToken::new(),
        &sink,
    )
    .expect("prepare the opened archive");
    assert_eq!(prepared.snapshot.entries.len(), count as usize);
    drop(prepared);
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.first().map(|sample| sample.entries), Some(0));
        assert!(
            seen.iter()
                .any(|sample| (1..u64::from(count)).contains(&sample.entries))
        );
        // The steps after the index count on while the entries stay.
        assert!(
            seen.windows(2).all(|pair| {
                (pair[0].entries, pair[0].steps) < (pair[1].entries, pair[1].steps)
            })
        );
        assert_eq!(
            seen.iter()
                .filter(|sample| sample.total_steps.is_some())
                .count(),
            3
        );
        assert!(
            seen.iter()
                .all(|sample| sample.total_entries == Some(u64::from(count)))
        );
        assert_eq!(
            seen.last().map(|sample| sample.entries),
            Some(u64::from(count))
        );
    }

    // Selecting a file starts no automatic preview: it would recheck more
    // than the background budget allows. Asking for it reads it.
    workspace.selected_entries = BTreeSet::from([0]);
    workspace.selected = Some(0);
    workspace.preview_selected(&context);
    assert!(workspace.current.is_none());
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    workspace.preview_requested(&context);
    finish_job_with_timeout(&mut workspace, Duration::from_secs(600));
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(workspace.preview.is_some());
}

#[cfg(feature = "native-capture")]
#[test]
fn windows_gallery_shows_provisional_rows_after_closing_the_previous_archive() {
    use crate::native_capture::{ReadyScene, Scene};

    let fixture = Fixture::new(b"previous.txt");
    let large = fixture.directory.join("Large listing.zip");
    write_many_entries(&large, 12_000, 0).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    super::rar_capture::files_sidebar(&mut workspace, &context);
    assert!(workspace.document.is_some());
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut frame = 0;
    let ready = loop {
        native_workspace_frame(
            &context,
            &mut workspace,
            egui::vec2(1100., 760.),
            frame,
            vec![],
        );
        frame += 1;
        if let Some(ready) = workspace
            .prepare_native_capture(Scene::ListPreparation, &context, &fixture.path)
            .unwrap()
        {
            break ready;
        }
        assert!(Instant::now() < deadline, "{}", workspace.status);
        std::thread::sleep(Duration::from_millis(2));
    };
    workspace.cancel_worker();
    workspace.capture_preparation_hold.take().unwrap().release();
    finish_job(&mut workspace);
    let ReadyScene::ListPreparation(report) = ready else {
        panic!("expected a partial index")
    };
    assert_eq!(report.total, 12_000);
    assert!((1..report.total).contains(&report.prepared));
    assert_eq!(report.first_visible_row, many_entries_name(0));
    assert!(workspace.document.is_none());
}
#[cfg(all(feature = "native-capture", target_os = "macos"))]
#[test]
fn list_preparation_capture_starts_from_an_empty_window_after_a_clean_document() {
    use crate::native_capture::{ReadyScene, Scene};

    let fixture = Fixture::new(b"first.txt");
    let large = fixture.directory.join("Large listing.zip");
    write_many_entries(&large, 12_000, 0).unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    super::rar_capture::files_sidebar(&mut workspace, &context);
    let deadline = Instant::now() + Duration::from_secs(30);
    for frame in 1.. {
        native_workspace_frame(
            &context,
            &mut workspace,
            egui::vec2(1100.0, 760.0),
            frame,
            vec![],
        );
        let next =
            workspace.prepare_native_capture(Scene::ListPreparation, &context, &fixture.path);
        if next.is_err() {
            workspace.finish_native_capture(&context).unwrap();
        }
        if let Some(ready) = next.unwrap() {
            let ReadyScene::ListPreparation(rows) = ready else {
                panic!("no progress")
            };
            assert!(workspace.document.is_none());
            assert!(workspace.current.is_some());
            assert_eq!(rows.first_visible_row, many_entries_name(0));
            assert!((1..12_000).contains(&rows.prepared));
            assert_eq!(rows.total, 12_000);
            workspace.finish_native_capture(&context).unwrap();
            return;
        }
        assert!(Instant::now() < deadline, "{}", workspace.status);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn opening_a_large_archive_shows_indexed_rows_and_stop_replaces_them() {
    let fixture = Fixture::new(b"unused.txt");
    let entries = 12_000;
    write_many_entries(&fixture.path, entries, 0).unwrap();
    let small = fixture.directory.join("small.zip");
    fs::write(&small, stored_zip(b"small.txt", b"small")).unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    context.enable_accesskit();
    let mut workspace = ArchiveWorkspace::default();
    let hold = jobs::open_hold::arm_preparation(&fixture.path);
    workspace.open(fixture.path.clone(), &context);

    let deadline = Instant::now() + Duration::from_secs(30);
    let progress = loop {
        workspace.poll();
        if let Some(progress) = hold.held() {
            break progress;
        }
        assert!(Instant::now() < deadline && workspace.current.is_some());
        std::thread::sleep(Duration::from_millis(2));
    };
    let size = egui::vec2(1100.0, 760.0);
    let opening = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let first = many_entries_name(0);
    let first_text = painted_text_rect(&opening, &first);
    let heading = painted_text_rect(&opening, "Entries indexed so far");
    let left_aligned = first_text
        .zip(heading)
        .is_some_and(|((row, _), (heading, _))| {
            (row.left() - heading.left() - super::super::CELL_HORIZONTAL_INSET).abs() < 2.0
        });
    let reports_preparation = workspace.status.starts_with("Preparing the list… ");
    let incomplete = workspace.document.is_none();
    let pane = crate::pane_focus::Pane::Archive.id();
    let labeled_in_archive = opening
        .platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|tree| {
            let mut children = vec![pane.accesskit_id()];
            while let Some(id) = children.pop() {
                if let Some((_, node)) = tree.nodes.iter().find(|(node_id, _)| *node_id == id) {
                    if node.label() == Some(first.as_str()) || node.value() == Some(first.as_str())
                    {
                        return true;
                    }
                    children.extend_from_slice(node.children());
                }
            }
            false
        });
    context.memory_mut(|memory| memory.request_focus(pane));
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        2,
        vec![egui::Event::Key {
            key: egui::Key::PageDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    // The scroller commits its offset after drawing the current frame.
    let paged_down = (3..6).any(|frame| {
        let scrolled = native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
        let visible = |name: &str| {
            painted_text_rect(&scrolled, name).is_some_and(|(text, clip)| clip.intersects(text))
        };
        !visible(&first) && (1..64).any(|index| visible(&many_entries_name(index)))
    });
    let archive_has_focus = context.memory(|memory| memory.has_focus(pane));
    workspace.cancel_worker();
    workspace.open(small, &context);
    hold.release();
    finish_job(&mut workspace);

    let reopened = native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
    assert!(painted_text_rect(&reopened, "small.txt").is_some());
    assert!(painted_text_rect(&reopened, &first).is_none());
    assert!((1..u64::from(entries)).contains(&progress.entries));
    assert!(reports_preparation);
    assert!(incomplete);
    assert!(heading.is_some());
    assert!(
        first_text.is_some(),
        "{first} was missing during list preparation"
    );
    assert!(
        left_aligned,
        "the partial rows should align with the list heading"
    );
    assert!(
        labeled_in_archive,
        "the partial rows should belong to the Archive pane"
    );
    assert!(
        archive_has_focus,
        "the Archive pane should keep its keyboard focus"
    );
    assert!(paged_down, "Page Down did not scroll the partial list");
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
    // The next open runs beside the canceled one, whose private files are
    // checked below.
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

/// Open `path` and hold it at its first report, where it stays through Stop
/// as in a read on a share that stopped answering. Then press Stop.
fn stop_a_stalled_open(
    workspace: &mut ArchiveWorkspace,
    path: &Path,
    context: &egui::Context,
) -> (std::sync::Arc<jobs::open_hold::Hold>, Instant) {
    let hold = jobs::open_hold::arm_first(path);
    workspace.open(path.to_path_buf(), context);
    let deadline = Instant::now() + Duration::from_secs(60);
    while hold.held().is_none() {
        assert!(Instant::now() < deadline, "the open did not start");
        std::thread::sleep(Duration::from_millis(2));
    }
    workspace.poll();
    let stopped = Instant::now();
    workspace.cancel();
    assert!(workspace.current.is_none());
    (hold, stopped)
}

fn archives(fixture: &Fixture, names: &[&str]) -> Vec<PathBuf> {
    names
        .iter()
        .map(|name| {
            let path = fixture.directory.join(format!("{name}.zip"));
            fs::write(&path, stored_zip(format!("{name}.txt").as_bytes(), b"x")).unwrap();
            path
        })
        .collect()
}

/// The name of the one entry of the open document.
fn shown_entry(workspace: &ArchiveWorkspace) -> Option<&str> {
    let document = workspace.document.as_ref()?;
    Some(&document.snapshot.entries[0].name.display)
}

#[test]
fn an_open_does_not_wait_for_a_canceled_one() {
    let fixture = Fixture::new(b"unused.txt");
    let paths = archives(&fixture, &["stalled", "next"]);
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let (hold, _) = stop_a_stalled_open(&mut workspace, &paths[0], &context);

    workspace.open(paths[1].clone(), &context);
    finish_job(&mut workspace);
    assert_eq!(shown_entry(&workspace), Some("next.txt"));
    let status = workspace.status.clone();

    // The canceled open returns: its reports and its result change nothing.
    hold.release();
    let deadline = Instant::now() + Duration::from_secs(60);
    while workspace.worker.as_ref().unwrap().opens_running() > 0 {
        assert!(Instant::now() < deadline, "the canceled open did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(20));
    workspace.poll();
    assert_eq!(shown_entry(&workspace), Some("next.txt"));
    assert_eq!(workspace.status, status);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
}

#[test]
fn an_open_is_refused_while_a_file_operation_runs() {
    let fixture = Fixture::new(b"unused.txt");
    let paths = archives(&fixture, &["first", "next"]);
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(paths[0].clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().unwrap();
    let worker = workspace.worker.as_mut().unwrap();
    let request = |request, task| jobs::Request {
        edition: arcforge_core::BuildVariant::Full.into(),
        ticket: Ticket {
            generation: 9,
            request,
        },
        order: Default::default(),
        cancel: Default::default(),
        task,
        zip_write_profile: Default::default(),
    };
    worker
        .submit(request(
            1,
            jobs::Task::Integrity {
                document,
                hash_entry: None,
            },
        ))
        .unwrap();
    let refused = worker.submit(request(
        2,
        jobs::Task::Open {
            path: paths[1].clone(),
            policy: Default::default(),
            preferences: None,
            how: jobs::OpenAs::Document,
            mode: jobs::ViewMode::Outline,
            password: None,
            open_as: None,
            sidecars: Vec::new(),
            memory: None,
        },
    ));
    assert!(
        matches!(refused, Err(ArchiveError::Unsupported(_))),
        "{refused:?}"
    );
    assert_eq!(worker.opens_running(), 0);
}

#[test]
fn an_open_waits_while_three_canceled_ones_are_still_ending() {
    let fixture = Fixture::new(b"unused.txt");
    let paths = archives(&fixture, &["one", "two", "three", "next", "other"]);
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let holds: Vec<_> = paths[..3]
        .iter()
        .map(|path| stop_a_stalled_open(&mut workspace, path, &context).0)
        .collect();

    // Stop also ends the open that waits.
    workspace.open(paths[4].clone(), &context);
    assert_eq!(workspace.status, STOPPING_OPENS);
    workspace.cancel();
    workspace.poll();
    assert!(workspace.current.is_none());
    assert_ne!(workspace.status, STOPPING_OPENS);

    workspace.open(paths[3].clone(), &context);
    for _ in 0..5 {
        workspace.poll();
        assert_eq!(workspace.status, STOPPING_OPENS);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(workspace.current.is_some());
    assert!(workspace.document.is_none());

    holds[1].release();
    let statuses = statuses_until_done(&mut workspace, Duration::from_secs(60));
    assert_eq!(shown_entry(&workspace), Some("next.txt"));
    assert_ne!(statuses.last().unwrap(), STOPPING_OPENS, "{statuses:?}");
    holds[0].release();
    holds[2].release();
}

#[test]
fn list_progress_does_not_replace_the_filename_cancellation_status() {
    let ticket = Ticket {
        generation: 1,
        request: 1,
    };
    let mut workspace = ArchiveWorkspace {
        current: Some(ticket),
        ..Default::default()
    };
    workspace.filename_review.applying = true;
    workspace.cancel();
    let cancellation = workspace.status.clone();
    assert!(cancellation.starts_with("Cancellation requested"));
    workspace.apply_progress(jobs::ProgressReply {
        ticket,
        progress: jobs::JobProgress::Open(jobs::preparation_sample(1024, 10_000), None),
    });
    assert_eq!(workspace.current, Some(ticket));
    assert_eq!(workspace.status, cancellation);
}

#[test]
fn list_progress_uses_a_percentage_for_the_known_entry_count() {
    use arcforge_core::archive::{OpenPhase, OpenProgress};

    assert_eq!(
        open_progress_status(&OpenProgress::entries(OpenPhase::Preparing, 2, Some(4))),
        "Preparing the list… 2 of 4 entries (50%)"
    );
    assert_eq!(
        open_progress_status(&OpenProgress::entries(OpenPhase::Preparing, 2, None)),
        "Preparing the list… 2 entries"
    );
    assert_eq!(
        open_progress_status(&OpenProgress::entries(OpenPhase::Preparing, 4, Some(4))),
        "Finalizing the list…"
    );
    assert_eq!(
        open_progress_status(&OpenProgress {
            steps: 3,
            total_steps: Some(4),
            ..OpenProgress::entries(OpenPhase::Preparing, 4, Some(4))
        }),
        "Finalizing the list… 75%"
    );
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
    workspace.preview_requested(&context);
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

/// Bytes decoded, such as the TAR in a `.tar.gz` or the files before an
/// entry of a solid archive, show apart from the file's bytes, with their
/// total only where the archive records it (#564). Without that total the
/// copy has no percentage.
#[test]
fn decoded_bytes_show_apart_from_the_files_bytes() {
    use arcforge_core::archive::{OpenPhase, OpenProgress};
    let listing = OpenProgress {
        entries: 1200,
        ..OpenProgress::bytes(OpenPhase::Reading, 3 * 1024 * 1024, Some(10 * 1024 * 1024))
    }
    .decoded(45 * 1024 * 1024, None);
    let status = open_progress_status(&listing);
    assert!(reports_open_progress(&status), "{status}");
    assert_eq!(
        status,
        "Reading archive metadata… 1200 entries · 3.0 MiB of 10.0 MiB (30%) · 45.0 MiB decoded"
    );
    let copying = OpenProgress::bytes(OpenPhase::Copying, 0, Some(12 * 1024 * 1024))
        .decoded(180 * 1024 * 1024, None);
    assert_eq!(
        open_progress_status(&copying),
        "Copying the archive to a private file… 0 B of 12.0 MiB · 180.0 MiB decoded to reach it"
    );
    let known = open_progress_status(&copying.decoded(180 * 1024 * 1024, Some(256 * 1024 * 1024)));
    // With both totals the share is of what is decoded and what is written.
    assert_eq!(
        known,
        "Copying the archive to a private file… 0 B of 12.0 MiB (67%) · 180.0 MiB of 256.0 MiB decoded to reach it"
    );
}

/// Opening a `.tar.gz` shows the TAR decoded apart from the compressed
/// bytes read, while the huge member in it is passed. The window keeps
/// only the latest report and the core sends one at most every 100 ms, so
/// a fast machine reads the whole stream between two of them: the job's
/// own reports are checked, where the last of the reading phase always
/// arrives, and then the status the window makes of them.
#[test]
fn opening_a_compressed_tar_shows_the_bytes_it_decodes() {
    use arcforge_core::archive::OpenPhase;
    use std::io::Write as _;
    let fixture = Fixture::new(b"unused.txt");
    let path = fixture.directory.join("huge.tar.gz");
    let tar = ustar(&[
        ("huge.bin", &vec![0x5a; 4 << 20]),
        ("after.txt", b"after\n"),
    ]);
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&tar).unwrap();
    let compressed = encoder.finish().unwrap();
    assert!(compressed.len() * 100 < tar.len());
    fs::write(&path, &compressed).unwrap();
    let request = jobs::Request {
        edition: arcforge_core::BuildVariant::Full.into(),
        ticket: jobs::Ticket {
            generation: 1,
            request: 1,
        },
        order: Default::default(),
        cancel: CancellationToken::new(),
        zip_write_profile: Default::default(),
        task: jobs::Task::Open {
            path,
            policy: FilenamePolicy::default(),
            preferences: None,
            how: jobs::OpenAs::Document,
            mode: ViewMode::Outline,
            password: None,
            open_as: None,
            sidecars: Vec::new(),
            memory: None,
        },
    };
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let report: jobs::ReportProgress = {
        let seen = Arc::clone(&seen);
        Arc::new(move |progress| {
            if let jobs::JobProgress::Open(sample, _) = progress {
                seen.lock().unwrap().push(sample);
            }
        })
    };
    assert!(jobs::execute(&request, &report).is_ok());
    let seen = seen.lock().unwrap();
    let reading = seen
        .iter()
        .rfind(|sample| sample.phase == OpenPhase::Reading)
        .expect("the open reports reading the archive");
    // The whole TAR was decoded from far fewer bytes of the file, and the
    // stream records no decoded size, so there is no total.
    assert_eq!(reading.decoded_bytes, tar.len() as u64, "{reading:?}");
    assert_eq!(reading.total_decoded_bytes, None);
    assert_eq!(reading.bytes, compressed.len() as u64);
    let status = open_progress_status(reading);
    assert!(
        status.starts_with("Reading archive metadata… ") && status.ends_with(" decoded"),
        "{status}"
    );
    // The share is of the file's bytes, not of the decoded ones.
    let (read, decoded) = status.rsplit_once(" · ").unwrap();
    assert!(read.ends_with(" (99%)"), "{status}");
    assert!(!decoded.contains('%'), "{status}");
}

#[test]
fn explicit_preview_reports_the_bytes_decoded_to_reach_the_selected_entry() {
    use std::io::Write;

    let fixture = Fixture::new(b"unused.txt");
    let path = fixture.directory.join("preview.tar.gz");
    let tar = ustar(&[
        ("earlier.bin", &vec![0x5a; 4 << 20]),
        ("after.txt", b"after\n"),
    ]);
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&tar).unwrap();
    fs::write(&path, encoder.finish().unwrap()).unwrap();

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path, &context);
    finish_job(&mut workspace);
    workspace.selected = Some(workspace.document.as_ref().unwrap().snapshot.entries[1].id);
    let (worker, requests, _replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    workspace.preview_requested(&context);
    let request = requests.try_recv().expect("explicit preview request");
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let report: jobs::ReportProgress = {
        let seen = Arc::clone(&seen);
        Arc::new(move |progress| seen.lock().unwrap().push(progress))
    };
    let result = jobs::execute(&request, &report).unwrap();
    assert!(matches!(result, Completed::Preview(_)));
    let samples = seen.lock().unwrap();
    // A small member can finish inside the reporting interval. The first
    // sample still describes real work on its compressed prefix.
    let Some(jobs::JobProgress::Preview(first)) = samples.first() else {
        panic!("the desktop received no preview progress");
    };
    workspace.status = "Extraction complete.".into();
    workspace.apply_progress(jobs::ProgressReply {
        ticket: request.ticket,
        progress: jobs::JobProgress::Preview(*first),
    });
    let text = workspace.preview_read_progress().expect("preview progress");
    assert!(text.starts_with("Reaching the file… "), "{text}");
    assert!(text.ends_with("of 4.0 MiB decoded"), "{text}");
    assert_eq!(workspace.status, "Extraction complete.");
    assert!(workspace.preview_status_line().is_none());

    assert!(workspace.stop_preview_read());
    workspace.apply_progress(jobs::ProgressReply {
        ticket: request.ticket,
        progress: jobs::JobProgress::Preview(*first),
    });
    assert_eq!(workspace.status, "Preview canceled.");
    assert!(workspace.preview_read_progress().is_none());
}

/// A TAR of `members`, each a file with a ustar header.
pub(super) fn ustar(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut tar = Vec::new();
    for (name, data) in members {
        let mut header = [0_u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[100..107].copy_from_slice(b"0000644");
        header[108..115].copy_from_slice(b"0000000");
        header[116..123].copy_from_slice(b"0000000");
        header[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
        header[136..147].copy_from_slice(b"00000000000");
        header[148..156].copy_from_slice(b"        ");
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        tar.extend_from_slice(&header);
        tar.extend_from_slice(data);
        tar.resize(tar.len().next_multiple_of(512), 0);
    }
    tar.resize(tar.len() + 1024, 0);
    tar
}

/// A copy or a read that goes on at a steady speed shows about how long it
/// still takes, and another open starts measuring again (#565).
#[test]
fn a_steady_read_shows_the_time_it_has_left() {
    use arcforge_core::archive::{OpenPhase, OpenProgress};
    let ticket = |request| jobs::Ticket {
        generation: 1,
        request,
    };
    let mut workspace = ArchiveWorkspace::default();
    let start = Instant::now();
    // 10 MiB a second of 620 MiB.
    let copying = |tenths: u64| {
        OpenProgress::bytes(
            OpenPhase::Copying,
            tenths * 1024 * 1024,
            Some(620 * 1024 * 1024),
        )
    };
    for tenths in 0..20 {
        workspace.show_open_progress(
            ticket(1),
            &copying(tenths),
            start + Duration::from_millis(tenths * 100),
        );
        assert!(!workspace.status.ends_with(" left"), "{}", workspace.status);
    }
    workspace.show_open_progress(ticket(1), &copying(20), start + Duration::from_secs(2));
    assert_eq!(
        workspace.status,
        "Copying the archive to a private file… 20.0 MiB of 620.0 MiB (3%) · about a minute left"
    );
    assert!(reports_open_progress(&workspace.status));
    // Another open has its own speed.
    workspace.show_open_progress(ticket(2), &copying(21), start + Duration::from_secs(3));
    assert_eq!(
        workspace.status,
        "Copying the archive to a private file… 21.0 MiB of 620.0 MiB (3%)"
    );
    // A report that comes after Stop leaves the line alone.
    workspace.status = "Cancellation requested…".into();
    workspace.show_open_progress(ticket(2), &copying(22), start + Duration::from_secs(4));
    assert_eq!(workspace.status, "Cancellation requested…");
}

/// An archive whose filename encoding is remembered has its names read once
/// more before the list is prepared, and the status counts them (#565).
#[test]
fn the_names_read_again_with_a_remembered_encoding_are_counted() {
    use arcforge_core::archive::{
        CancellationToken, FilenameChoice, FilenameEncoding, OpenPhase, OpenProgressSink,
        remember_filename_policy,
    };
    let fixture = Fixture::new(b"unused.txt");
    write_many_entries(&fixture.path, 5_000, 0).unwrap();
    let cancel = CancellationToken::new();
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Cp866),
            recovery: false,
            representation: None,
        },
        ..FilenamePolicy::default()
    };
    let open = |policy: &FilenamePolicy| {
        open_archive(
            &fixture.path,
            policy,
            &ArchiveLimits::user_started(),
            &cancel,
        )
        .unwrap()
    };
    let store = fixture.directory.join("preferences").join("names.json");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    remember_filename_policy(&store, &open(&policy), now, &cancel).unwrap();

    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = {
        let seen = seen.clone();
        OpenProgressSink::new(move |sample| seen.lock().unwrap().push(sample))
    };
    let document = crate::filename_review::load_preferences(
        open(&FilenamePolicy::default()),
        Some(&store),
        &cancel,
        &sink,
        None,
    )
    .unwrap();
    assert!(document.filename_preferences.active);
    assert_eq!(document.source.policy, policy);
    let seen = seen.lock().unwrap();
    let names = seen
        .iter()
        .filter(|sample| sample.phase == OpenPhase::Listing)
        .collect::<Vec<_>>();
    assert_eq!(names.first().map(|sample| sample.entries), Some(0));
    assert!(
        names
            .iter()
            .all(|sample| sample.total_entries == Some(5_000))
    );
    // The list is prepared after the names, not between them.
    let first = seen
        .iter()
        .position(|sample| sample.phase == OpenPhase::Preparing)
        .unwrap();
    assert_eq!(seen[first].entries, 0);
    assert!(
        seen[..first]
            .iter()
            .all(|sample| sample.phase == OpenPhase::Listing)
    );
    assert!(
        seen[first..]
            .iter()
            .all(|sample| sample.phase == OpenPhase::Preparing)
    );
}

/// A password's key derivation reads nothing; the status says what it is
/// and how far it has come, and never 100% before the next phase.
#[test]
fn a_password_check_shows_its_share_done() {
    use arcforge_core::archive::{OpenPhase, OpenProgress};
    let status = open_progress_status(&OpenProgress::steps(
        OpenPhase::Password,
        1 << 16,
        Some(1 << 18),
    ));
    assert!(reports_open_progress(&status), "{status}");
    assert_eq!(status, "Checking the password… 25%");
    assert_eq!(
        open_progress_status(&OpenProgress::steps(OpenPhase::Password, 9, Some(9))),
        "Checking the password… 99%"
    );
    assert_eq!(
        open_progress_status(&OpenProgress::new(OpenPhase::Password)),
        "Checking the password…"
    );
}

/// The search after a program, each volume of a set and a ZIP's second hash
/// of its directory say what they read and how far they are.
#[test]
fn the_search_volumes_and_second_hash_show_their_bytes() {
    use arcforge_core::archive::{OpenPhase, OpenProgress};
    let detecting = open_progress_status(&OpenProgress::bytes(
        OpenPhase::Detecting,
        4 * 1024 * 1024,
        Some(8 * 1024 * 1024),
    ));
    assert!(reports_open_progress(&detecting), "{detecting}");
    assert_eq!(
        detecting,
        "Looking for the archive… 4.0 MiB of 8.0 MiB (50%)"
    );
    let joining = open_progress_status(&OpenProgress::bytes(OpenPhase::Joining, 1024, Some(2048)));
    assert!(reports_open_progress(&joining), "{joining}");
    assert_eq!(joining, "Joining the volumes… 1.0 KiB of 2.0 KiB (50%)");
    let volume = OpenProgress {
        volume: 2,
        total_volumes: Some(5),
        ..OpenProgress::bytes(OpenPhase::Reading, 1024, Some(2048))
    };
    assert_eq!(
        open_progress_status(&volume),
        "Reading archive metadata… volume 2 of 5 · 1.0 KiB of 2.0 KiB"
    );
    assert_eq!(
        open_progress_status(&OpenProgress {
            total_volumes: None,
            ..volume
        }),
        "Reading archive metadata… volume 2 · 1.0 KiB of 2.0 KiB"
    );
    let rehash = open_progress_status(&OpenProgress::bytes(
        OpenPhase::Verifying,
        3 * 1024 * 1024,
        Some(6 * 1024 * 1024),
    ));
    assert!(reports_open_progress(&rehash), "{rehash}");
    assert_eq!(
        rehash,
        "Verifying archive metadata… 3.0 MiB of 6.0 MiB (50%)"
    );
}

fn millis(duration: Duration) -> String {
    format!("{:.0} ms", duration.as_secs_f64() * 1000.0)
}

/// Poll every 2 ms, as a frame would, until `done`, and return each status
/// line with when it first showed.
fn timeline(
    workspace: &mut ArchiveWorkspace,
    start: Instant,
    done: impl Fn(&ArchiveWorkspace) -> bool,
) -> Vec<(Duration, String)> {
    let deadline = start + Duration::from_secs(900);
    let mut seen: Vec<(Duration, String)> = Vec::new();
    while !done(workspace) {
        workspace.poll();
        if seen.last().map(|(_, status)| status) != Some(&workspace.status) {
            seen.push((start.elapsed(), workspace.status.clone()));
        }
        assert!(Instant::now() < deadline, "the open did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
    seen
}

/// Open the ZIP64 of `count` entries at `path` and print how its status
/// moved until the document showed.
fn measure_whole_open(path: &Path, count: u32, context: &egui::Context) {
    let mut workspace = ArchiveWorkspace::default();
    let start = Instant::now();
    workspace.open(path.to_path_buf(), context);
    let seen = timeline(&mut workspace, start, |workspace| {
        workspace.current.is_none()
    });
    let total = start.elapsed();
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(
        workspace
            .document
            .as_ref()
            .map(|document| document.snapshot.entries.len()),
        Some(count as usize)
    );
    let first = seen
        .iter()
        .find(|(_, status)| reports_open_progress(status))
        .map_or("none".to_owned(), |(at, _)| millis(*at));
    let mut gap = (Duration::ZERO, String::new());
    let mut at = Duration::ZERO;
    for (time, status) in &seen {
        if *time - at > gap.0 {
            gap = (*time - at, status.clone());
        }
        at = *time;
    }
    if total - at > gap.0 {
        gap = (total - at, "the document".into());
    }
    let preparing = seen
        .iter()
        .find(|(_, status)| status.starts_with("Preparing the list… "))
        .map_or("none".to_owned(), |(at, _)| millis(total - *at));
    println!(
        "DESKTOP | ZIP64, {count} entries | {} statuses | first progress {first} | longest gap {} before \"{}\" | preparing the list {preparing} | total {} |",
        seen.len(),
        millis(gap.0),
        gap.1.chars().take(40).collect::<String>(),
        millis(total),
    );
}

/// Measurements for #544 of the desktop's side of an open: how its status
/// line moves, how long the list takes to prepare after the archive is
/// read, and how soon another open runs after Stop. Ignored by default;
/// run with `cargo test -p arcforge-ui-egui --release --lib
/// measure_desktop_open -- --ignored --nocapture --test-threads=1`.
#[test]
#[ignore = "measurement: writes a large fixture"]
fn measure_desktop_open() {
    let fixture = Fixture::new(b"unused.txt");
    let count = 200_000;
    write_many_entries(&fixture.path, count, 300).unwrap();
    let small = fixture.directory.join("small.zip");
    fs::write(&small, stored_zip(b"small.txt", b"small")).unwrap();
    let context = egui::Context::default();

    measure_whole_open(&fixture.path, count, &context);

    // Stop at each stage, then open a small archive beside the canceled
    // open.
    for (stage, prefix) in [
        ("reading", "Reading archive metadata… "),
        ("checking", "Checking entry headers… "),
        ("preparing the list", "Preparing the list… "),
    ] {
        let mut workspace = ArchiveWorkspace::default();
        let start = Instant::now();
        workspace.open(fixture.path.clone(), &context);
        timeline(&mut workspace, start, |workspace| {
            workspace.status.starts_with(prefix) || workspace.current.is_none()
        });
        assert!(workspace.current.is_some(), "the open ended before {stage}");
        assert!(workspace.document.is_none());
        let stopped = Instant::now();
        workspace.cancel_worker();
        assert!(workspace.document.is_none());
        assert!(workspace.current.is_none());
        let acknowledged = stopped.elapsed();
        workspace.open(small.clone(), &context);
        finish_job_with_timeout(&mut workspace, Duration::from_secs(600));
        let next = stopped.elapsed();
        assert_eq!(
            workspace
                .document
                .as_ref()
                .map(|document| document.snapshot.entries.len()),
            Some(1)
        );
        println!(
            "DESKTOP-CANCEL | ZIP64, {count} entries, Stop while {stage} | Stop shown after {} | the next open done {} after Stop |",
            millis(acknowledged),
            millis(next),
        );
    }

    // Stop an open whose first read does not return, and open the small
    // archive while that one is still held.
    let mut workspace = ArchiveWorkspace::default();
    let (hold, stopped) = stop_a_stalled_open(&mut workspace, &fixture.path, &context);
    workspace.open(small, &context);
    finish_job_with_timeout(&mut workspace, Duration::from_secs(600));
    assert_eq!(shown_entry(&workspace), Some("small.txt"));
    println!(
        "DESKTOP-CANCEL | ZIP64, {count} entries, Stop while a read stalls | the next open done {} after Stop |",
        millis(stopped.elapsed()),
    );
    hold.release();

    // The same open with a million entries.
    let count = 1_000_000;
    write_many_entries(&fixture.path, count, 0).unwrap();
    measure_whole_open(&fixture.path, count, &context);
}
