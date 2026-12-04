//! Work the user starts on an opened archive has no entry, size or time
//! limit in the desktop: the folder view shows every folder, and a listing
//! export, a filename review, Convert Filenames to UTF-8, the portable
//! cleanup review and a save show their progress in the status bar, where
//! Stop ends them without leaving a file behind (#458).

use std::time::{Duration, Instant};

use arcforge_core::archive::{ListingFormat, ListingScope};
use arcforge_core::settings::ZipWriteProfile;

use super::*;
use crate::filename_review::{PreparedChange, ReviewPurpose, ReviewScope};

use super::large_open::many_entries::{many_entries_name, write_named_entries};

const COUNT: u32 = 100_001;
const LONG: Duration = Duration::from_secs(900);

fn left_in(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Poll until the job ends, collecting each status line it showed.
fn statuses_until_done(workspace: &mut ArchiveWorkspace) -> Vec<String> {
    let deadline = Instant::now() + LONG;
    let mut statuses: Vec<String> = Vec::new();
    while workspace.current.is_some() {
        workspace.poll();
        if statuses.last() != Some(&workspace.status) {
            statuses.push(workspace.status.clone());
        }
        assert!(Instant::now() < deadline, "the job did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
    statuses
}

/// Poll until the status starts with `start`, while the job runs.
fn wait_for_status(workspace: &mut ArchiveWorkspace, start: &str) {
    let deadline = Instant::now() + LONG;
    while !workspace.status.starts_with(start) {
        workspace.poll();
        assert!(
            workspace.current.is_some(),
            "the job ended before showing {start:?}: {}",
            workspace.status
        );
        assert!(Instant::now() < deadline, "no {start:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn open_large(fixture: &Fixture, context: &egui::Context) -> ArchiveWorkspace {
    open_large_named(fixture, context, many_entries_name)
}

/// Open `COUNT` entries named `name(index)`, with a directory over 32 MiB.
fn open_large_named(
    fixture: &Fixture,
    context: &egui::Context,
    name: impl Fn(u32) -> String,
) -> ArchiveWorkspace {
    let directory = write_named_entries(&fixture.path, COUNT, 300, name).unwrap();
    assert!(directory > ArchiveLimits::default().max_metadata_bytes);
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), context);
    finish_job_with_timeout(&mut workspace, LONG);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    workspace
}

#[test]
fn the_folder_view_shows_every_folder_of_a_large_archive() {
    let fixture = Fixture::new(b"unused.txt");
    // Twenty thousand folders, and one name 30,000 folders deep whose
    // folder paths would take about 900 MB as separate strings.
    let depth = 30_000;
    let count = 20_001;
    write_named_entries(&fixture.path, count, 0, |index| {
        if index == 0 {
            format!("{}f", "x/".repeat(depth))
        } else {
            format!("p{index:05}/f.txt")
        }
    })
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job_with_timeout(&mut workspace, LONG);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.folders.len(), depth + count as usize - 1);
    let deepest = "x/".repeat(depth);
    assert!(document.folders.binary_search(&deepest).is_ok());
    assert!(document.folders.binary_search("p20000/").is_ok());
    let bytes: usize = document.folders.iter().map(str::len).sum();
    assert!(bytes > 8 * 1024 * 1024, "{bytes} bytes of folder paths");
    assert!(!workspace.status.contains("folder"), "{}", workspace.status);

    workspace.navigate(Some("p20000/".into()), &context);
    finish_job_with_timeout(&mut workspace, LONG);
    let document = workspace.document.as_ref().unwrap();
    let names: Vec<_> = workspace
        .rows
        .iter()
        .map(|&row| row_display_name(document, row, workspace.applied_view_mode))
        .collect();
    assert_eq!(names, ["f.txt"]);
}

#[test]
fn listing_export_and_filename_review_show_progress_and_stop_ends_them() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = open_large(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();

    // Export Listing reports the entries it has written.
    let listing = fixture.directory.join("listing.csv");
    workspace.open_listing(ListingScope::Archive, ListingFormat::Csv, &context);
    finish_job_with_timeout(&mut workspace, LONG);
    assert!(workspace.listing.prepared.is_some(), "{}", workspace.status);
    workspace.start_listing_export(listing.clone(), &context);
    let statuses = statuses_until_done(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(
        statuses
            .iter()
            .any(|status| status == "Exporting archive listing… verifying entry headers"),
        "{statuses:?}"
    );
    assert!(
        statuses.iter().any(|status| {
            status.starts_with("Exporting archive listing… ")
                && status.ends_with(&format!(" of {COUNT} entries"))
        }),
        "{statuses:?}"
    );
    assert_eq!(
        workspace.listing.report.as_ref().unwrap().records,
        COUNT as usize
    );
    let text = fs::read_to_string(&listing).unwrap();
    assert!(text.contains(&many_entries_name(COUNT - 1)));

    // Stop ends the next export before it publishes: no listing, no stage.
    let stopped = fixture.directory.join("stopped.csv");
    workspace.open_listing(ListingScope::Archive, ListingFormat::Csv, &context);
    finish_job_with_timeout(&mut workspace, LONG);
    workspace.start_listing_export(stopped.clone(), &context);
    wait_for_status(&mut workspace, "Exporting archive listing… ");
    workspace.cancel_worker();
    finish_job_with_timeout(&mut workspace, LONG);
    assert!(!stopped.exists());
    assert_eq!(left_in(&fixture.directory), ["fixture.zip", "listing.csv"]);

    // The filename review checks every entry and reports how far it is.
    workspace.begin_filename_review(
        ReviewPurpose::Interpretation,
        ReviewScope::Archive,
        &context,
    );
    let statuses = statuses_until_done(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(
        statuses.iter().any(|status| {
            status.starts_with("Preparing filename changes for review… ")
                && status.ends_with(&format!(" of {COUNT} entries"))
        }),
        "{statuses:?}"
    );
    assert!(workspace.filename_review.prepared.is_some());

    // Stop ends a review and leaves the document as it was.
    workspace.cancel_filename_review();
    workspace.begin_filename_review(
        ReviewPurpose::Interpretation,
        ReviewScope::Archive,
        &context,
    );
    wait_for_status(&mut workspace, "Preparing filename changes for review… ");
    workspace.cancel_filename_review();
    assert!(workspace.current.is_none());
    assert!(workspace.filename_review.prepared.is_none());
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.entries.len(),
        COUNT as usize
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_eq!(left_in(&fixture.directory), ["fixture.zip", "listing.csv"]);
}

#[test]
fn a_canceled_save_of_a_large_archive_keeps_the_source_and_leaves_no_file() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = open_large(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();
    workspace.edit(
        crate::edits::EditAction::Rename {
            key: RowKey::Folder("d0000/".into()),
            name: "renamed".into(),
        },
        &context,
    );
    finish_job_with_timeout(&mut workspace, LONG);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(workspace.has_staged_edits());
    workspace.zip_write_profile = ZipWriteProfile::LargeArchives;

    let output = fixture.directory.join("saved.zip");
    for destination in [
        SaveDestination::NewFile(output.clone()),
        SaveDestination::ReplaceSource,
    ] {
        workspace.start_save(destination.clone(), &context);
        assert!(workspace.current.is_some(), "{destination:?}");
        // Let the save start writing, then stop it.
        wait_for_status(&mut workspace, "Saving the archive… writing ");
        workspace.cancel_worker();
        finish_job_with_timeout(&mut workspace, LONG);
        assert!(workspace.has_staged_edits(), "{destination:?}");
        assert_eq!(
            fs::read(&fixture.path).unwrap(),
            original,
            "{destination:?}"
        );
        assert_eq!(
            left_in(&fixture.directory),
            ["fixture.zip"],
            "{destination:?}"
        );
    }

    // A save that runs to the end shows each step with the entries done.
    workspace.start_save(SaveDestination::NewFile(output.clone()), &context);
    let statuses = statuses_until_done(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    for (step, count) in [
        ("checking", format!(" of {COUNT} entries")),
        ("writing", format!(" of {COUNT} entries, ")),
        ("verifying", format!(" of {COUNT} written entries")),
    ] {
        let start = format!("Saving the archive… {step} ");
        assert!(
            statuses
                .iter()
                .any(|status| status.starts_with(&start) && status.contains(&count)),
            "{step}: {statuses:?}"
        );
    }
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_eq!(left_in(&fixture.directory), ["fixture.zip", "saved.zip"]);
}

#[test]
fn convert_filenames_reviews_and_applies_every_entry_of_a_large_archive() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = open_large(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();
    let review = "Preparing filename changes for review… ";

    // Stop ends the review and leaves the document as it was.
    workspace.begin_filename_review(ReviewPurpose::Conversion, ReviewScope::Archive, &context);
    wait_for_status(&mut workspace, review);
    workspace.cancel_filename_review();
    assert!(workspace.current.is_none());
    assert!(workspace.filename_review.prepared.is_none());
    assert!(!workspace.has_staged_edits());

    // The review converts every entry and reports how far it is.
    workspace.begin_filename_review(ReviewPurpose::Conversion, ReviewScope::Archive, &context);
    let statuses = statuses_until_done(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(
        statuses.iter().any(|status| status.starts_with(review)
            && status.ends_with(&format!(" of {COUNT} entries"))),
        "{statuses:?}"
    );
    let prepared = workspace.filename_review.prepared.clone().unwrap();
    let PreparedChange::Conversion(plan) = &prepared.change else {
        panic!("not a conversion");
    };
    assert_eq!(plan.conversions.len(), COUNT as usize);

    // Apply checks every entry again and stages each conversion.
    workspace.apply_filename_review(&context);
    let statuses = statuses_until_done(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(
        statuses.iter().any(|status| {
            status.starts_with("Applying the reviewed filenames… ")
                && status.ends_with(&format!(" of {COUNT} entries"))
        }),
        "{statuses:?}"
    );
    assert_eq!(
        workspace.document.as_ref().unwrap().edits.converted_count(),
        COUNT as usize
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_eq!(left_in(&fixture.directory), ["fixture.zip"]);
}

/// Every ten-thousandth entry is a macOS metadata file. Its one-byte
/// payload is not one the cleanup can verify, so the review keeps it.
fn with_metadata_files(index: u32) -> String {
    match index % 10_000 {
        0 => format!("__MACOSX/d{index:07}/._f.txt"),
        1 => format!("d{index:07}/.DS_Store"),
        _ => many_entries_name(index),
    }
}

#[test]
fn the_cleanup_review_checks_every_entry_of_a_large_archive_and_stop_ends_it() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = open_large_named(&fixture, &context, with_metadata_files);
    let original = fs::read(&fixture.path).unwrap();
    let checking = "Checking metadata artifacts… ";

    workspace.request_cleanup(&context);
    wait_for_status(&mut workspace, checking);
    workspace.cancel_worker();
    finish_job_with_timeout(&mut workspace, LONG);
    assert!(workspace.cleanup_review.is_none());
    assert!(!workspace.has_staged_edits());

    workspace.request_cleanup(&context);
    let statuses = statuses_until_done(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(
        statuses.iter().any(|status| status.starts_with(checking)
            && status.ends_with(&format!(" of {COUNT} entries"))),
        "{statuses:?}"
    );
    let plan = &workspace.cleanup_review.as_ref().unwrap().plan;
    let candidates = (0..COUNT).filter(|index| index % 10_000 < 2).count();
    assert!(plan.removals.is_empty());
    assert_eq!(plan.retained_candidates.len(), candidates);
    assert!(!workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_eq!(left_in(&fixture.directory), ["fixture.zip"]);
}
