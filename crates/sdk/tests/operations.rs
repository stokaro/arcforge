//! The facade's operations on real files: each test writes its own inputs
//! in a fresh temporary folder.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use arcforge_sdk::{
    Archive, CreateOptions, EntryKind, ErrorCode, ExtractOptions, Format, Job, Limits, OnConflict,
    OpenOptions, Operation, SaveTo, TestOutcome, create,
};

/// A stored ZIP of `files`, names as given, written by hand so a test can
/// hold names no writer accepts, such as `../escape.txt`.
fn stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = bytes.len() as u32;
        let crc = crc32fast::hash(data);
        let size = data.len() as u32;
        let name_length = name.len() as u16;
        bytes.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        bytes.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0]);
        for value in [crc, size, size] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&name_length.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        central.extend_from_slice(&[20, 3, 20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0]);
        for value in [crc, size, size] {
            central.extend_from_slice(&value.to_le_bytes());
        }
        central.extend_from_slice(&name_length.to_le_bytes());
        central.extend_from_slice(&[0; 8]);
        central.extend_from_slice(&0o100_644_u32.wrapping_shl(16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let start = bytes.len() as u32;
    let count = files.len() as u16;
    bytes.extend_from_slice(&central);
    bytes.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    bytes.extend_from_slice(&[0, 0, 0, 0]);
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&(central.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&start.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes
}

/// A folder with two files and a subfolder, and a ZIP made of it.
fn sample(directory: &Path, format: Format) -> std::path::PathBuf {
    let input = directory.join("input");
    fs::create_dir_all(input.join("docs")).unwrap();
    fs::write(input.join("readme.txt"), b"hello from arcforge\n").unwrap();
    fs::write(input.join("docs/data.bin"), vec![7_u8; 64 * 1024]).unwrap();
    let archive = directory.join(format!("sample.{}", format.extension()));
    let summary = create(
        &[&input],
        &archive,
        &CreateOptions::default().with_format(format),
        &Job::new(),
    )
    .unwrap();
    assert_eq!(summary.files, 2);
    archive
}

#[test]
fn creates_lists_tests_and_extracts_each_format() {
    for format in [
        Format::Zip,
        Format::SevenZip,
        Format::Tar,
        Format::TarGz,
        Format::TarXz,
    ] {
        let directory = tempfile::tempdir().unwrap();
        let path = sample(directory.path(), format);
        let job = Job::new();
        let archive = Archive::open(&path, &OpenOptions::default(), &job).unwrap();
        let files: Vec<_> = archive
            .entries()
            .iter()
            .filter(|entry| entry.kind == EntryKind::File)
            .map(|entry| entry.path.as_str())
            .collect();
        assert!(files.contains(&"input/readme.txt"), "{format:?}: {files:?}");
        assert!(
            files.contains(&"input/docs/data.bin"),
            "{format:?}: {files:?}"
        );
        assert!(archive.supports(Operation::Extract));
        let tested = archive.test(&job).unwrap();
        // A plain TAR records no checksum of the data it holds.
        let expected = if format == Format::Tar {
            TestOutcome::Unverified
        } else {
            TestOutcome::Verified
        };
        assert_eq!(tested.outcome, expected, "{format:?}");
        let output = directory.path().join("output");
        let extracted = archive
            .extract(&output, &ExtractOptions::default(), &job)
            .unwrap();
        assert_eq!(extracted.files_written, 2, "{format:?}");
        // A TAR's members have no checksum of their own to check.
        let checked = matches!(format, Format::Zip | Format::SevenZip);
        assert_eq!(extracted.verified, checked, "{format:?}");
        assert_eq!(
            fs::read(output.join("input/readme.txt")).unwrap(),
            b"hello from arcforge\n"
        );
    }
}

/// ZIP and TAR store symbolic links as links, counted apart from the
/// files, and warn about a link that leads out of the archive; 7z leaves
/// them out.
#[test]
#[cfg(unix)]
fn create_counts_links_and_warns_about_one_that_leads_out() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("input");
    fs::create_dir(&input).unwrap();
    fs::write(input.join("readme.txt"), b"hello from arcforge\n").unwrap();
    std::os::unix::fs::symlink("readme.txt", input.join("latest")).unwrap();
    std::os::unix::fs::symlink("/etc/hosts", input.join("hosts")).unwrap();
    for (format, links) in [(Format::Zip, 2), (Format::TarGz, 2), (Format::SevenZip, 0)] {
        let archive = directory
            .path()
            .join(format!("links.{}", format.extension()));
        let summary = create(
            &[&input],
            &archive,
            &CreateOptions::default().with_format(format),
            &Job::new(),
        )
        .unwrap();
        assert_eq!(
            (summary.files, summary.links, summary.folders),
            (1, links, 1),
            "{format:?}"
        );
        let warned: Vec<_> = summary
            .warnings
            .iter()
            .filter(|warning| {
                warning.starts_with(
                    "\"input/hosts\" is a link to the absolute path \"/etc/hosts\". It is stored \
                     as it is, as tar stores it",
                )
            })
            .collect();
        assert_eq!(
            warned.len(),
            links.min(1) as usize,
            "{:?}",
            summary.warnings
        );
    }
}

#[test]
fn a_limit_stops_extraction_before_it_writes_more() {
    let directory = tempfile::tempdir().unwrap();
    let path = sample(directory.path(), Format::Zip);
    let archive = Archive::open(&path, &OpenOptions::default(), &Job::new()).unwrap();
    let job = Job::new().with_limits(Limits::default().with_max_output_bytes(1024));
    let error = archive
        .extract(
            directory.path().join("out"),
            &ExtractOptions::default(),
            &job,
        )
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::LimitExceeded, "{error}");
}

#[test]
fn a_canceled_job_stops_and_reports_canceled() {
    let directory = tempfile::tempdir().unwrap();
    let path = sample(directory.path(), Format::Zip);
    let canceled = Arc::new(AtomicBool::new(false));
    let job = Job::new();
    let handle = job.cancel_handle();
    let seen = Arc::clone(&canceled);
    let job = job.with_progress(move |_| {
        handle.cancel();
        seen.store(true, Ordering::SeqCst);
    });
    let archive = Archive::open(&path, &OpenOptions::default(), &Job::new()).unwrap();
    let error = archive
        .extract(
            directory.path().join("out"),
            &ExtractOptions::default(),
            &job,
        )
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::Canceled, "{error}");
    assert!(canceled.load(Ordering::SeqCst));
    let error = archive.test(&job).unwrap_err();
    assert_eq!(error.code(), ErrorCode::Canceled);
}

/// Such an entry is left out and counted, whatever the paths of the others are.
#[test]
fn a_path_that_is_only_too_long_does_not_fail_the_call() {
    let directory = tempfile::tempdir().unwrap();
    let long = "d/".repeat(5000) + "x.txt";
    for (name, other) in [("plain", "ok.txt"), ("dots", "a/../ok.txt")] {
        let path = directory.path().join(format!("{name}.zip"));
        let entries: [(&str, &[u8]); 2] = [(&long, b"deep"), (other, b"fine")];
        fs::write(&path, stored_zip(&entries)).unwrap();
        let job = Job::new();
        let archive = Archive::open(&path, &OpenOptions::default(), &job).unwrap();
        let output = directory.path().join(name);
        let summary = archive
            .extract(&output, &ExtractOptions::default(), &job)
            .unwrap();
        assert_eq!(
            (summary.files_written, summary.left_out),
            (1, 1),
            "{summary:?}"
        );
        assert_eq!(fs::read(output.join("ok.txt")).unwrap(), b"fine");
    }
}

#[test]
fn an_entry_that_would_leave_the_destination_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("escape.zip");
    fs::write(
        &path,
        stored_zip(&[("ok.txt", b"fine"), ("../escape.txt", b"outside")]),
    )
    .unwrap();
    let job = Job::new();
    let outcome = Archive::open(&path, &OpenOptions::default(), &job).and_then(|archive| {
        archive.extract(
            directory.path().join("out"),
            &ExtractOptions::default(),
            &job,
        )
    });
    let error = outcome.unwrap_err();
    assert_eq!(error.code(), ErrorCode::UnsafePath, "{error:?}");
    assert!(!directory.path().join("escape.txt").exists());
    assert!(!directory.path().join("out").exists());
}

#[test]
fn edits_save_a_copy_and_a_failed_save_keeps_the_source() {
    let directory = tempfile::tempdir().unwrap();
    let path = sample(directory.path(), Format::Zip);
    let original = fs::read(&path).unwrap();
    let job = Job::new();
    let archive = Archive::open(&path, &OpenOptions::default(), &job).unwrap();
    let readme = archive
        .entries()
        .iter()
        .find(|entry| entry.path == "input/readme.txt")
        .unwrap()
        .id;

    let copy = directory.path().join("without-readme.zip");
    let saved = archive
        .delete(&[readme], SaveTo::NewFile(&copy), &job)
        .unwrap();
    assert_eq!(saved.entries_removed, 1);
    let reopened = Archive::open(&copy, &OpenOptions::default(), &job).unwrap();
    assert!(
        reopened
            .entries()
            .iter()
            .all(|entry| entry.path != "input/readme.txt")
    );

    // The destination exists now: the save fails and changes nothing.
    let error = archive
        .rename(readme, "notes.txt", SaveTo::NewFile(&copy), &job)
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::DestinationExists, "{error:?}");
    assert_eq!(fs::read(&path).unwrap(), original);

    // A canceled save changes nothing either.
    let canceled = Job::new();
    canceled.cancel();
    let error = archive
        .rename(readme, "notes.txt", SaveTo::ReplaceSource, &canceled)
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::Canceled);
    assert_eq!(fs::read(&path).unwrap(), original);

    let renamed = directory.path().join("renamed.zip");
    archive
        .rename(readme, "notes.txt", SaveTo::NewFile(&renamed), &job)
        .unwrap();
    let reopened = Archive::open(&renamed, &OpenOptions::default(), &job).unwrap();
    assert!(
        reopened
            .entries()
            .iter()
            .any(|entry| entry.path == "input/notes.txt")
    );
}

/// The library cannot ask, so a save of the archive of an app says in its
/// warnings that the app may not open.
#[test]
fn a_save_of_an_asar_archive_has_the_warning() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("app.asar");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/asar/app.asar");
    fs::copy(fixture, &path).unwrap();
    let job = Job::new();
    let archive = Archive::open(&path, &OpenOptions::default(), &job).unwrap();
    let main = archive
        .entries()
        .iter()
        .find(|entry| entry.path == "main.js")
        .unwrap()
        .id;
    let copy = directory.path().join("copy.asar");
    for (to, end) in [
        (
            SaveTo::NewFile(&copy),
            "so the changed copy may not work in place of the original.",
        ),
        (
            SaveTo::ReplaceSource,
            "The app might not open after this change.",
        ),
    ] {
        let saved = archive.rename(main, "start.js", to, &job).unwrap();
        assert_eq!(saved.warnings.len(), 1, "{:?}", saved.warnings);
        assert!(
            saved.warnings[0].starts_with("“app.asar” belongs to an app.")
                && saved.warnings[0].ends_with(end),
            "{:?}",
            saved.warnings
        );
    }
}

#[test]
fn extraction_into_an_existing_folder_follows_the_conflict_choice() {
    let directory = tempfile::tempdir().unwrap();
    let path = sample(directory.path(), Format::Zip);
    let job = Job::new();
    let archive = Archive::open(&path, &OpenOptions::default(), &job).unwrap();
    let output = directory.path().join("out");
    fs::create_dir_all(output.join("input")).unwrap();
    fs::write(output.join("input/readme.txt"), b"mine").unwrap();
    let error = archive
        .extract(
            &output,
            &ExtractOptions::default().into_existing(OnConflict::Stop),
            &job,
        )
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::DestinationExists, "{error:?}");
    let summary = archive
        .extract(
            &output,
            &ExtractOptions::default().into_existing(OnConflict::Skip),
            &job,
        )
        .unwrap();
    assert_eq!(summary.files_written, 1);
    assert_eq!(fs::read(output.join("input/readme.txt")).unwrap(), b"mine");
}

/// The files before the cut are extracted, and the summary says that the
/// archive can have more.
#[test]
fn an_archive_that_ends_too_early_is_extracted_and_said_to_be_damaged() {
    let directory = tempfile::tempdir().unwrap();
    let path = sample(directory.path(), Format::Tar);
    let extract = |name: &str| {
        Archive::open(&path, &OpenOptions::default(), &Job::new())
            .unwrap()
            .extract(
                directory.path().join(name),
                &ExtractOptions::default(),
                &Job::new(),
            )
            .unwrap()
    };
    assert_eq!(extract("whole").archive_damage, None);

    let mut bytes = fs::read(&path).unwrap();
    let last = b"hello from";
    let at = bytes.windows(last.len()).position(|part| part == last);
    bytes.truncate(at.unwrap() + last.len());
    fs::write(&path, bytes).unwrap();
    let summary = extract("cut");
    assert_eq!((summary.files_written, summary.unread), (1, 0));
    assert!(!summary.verified);
    let damage = summary.archive_damage.unwrap();
    assert!(damage.starts_with("The archive is damaged at byte "));
    assert_eq!(summary.warnings, [damage]);
}

#[test]
fn a_name_the_folder_cannot_use_is_changed_unless_names_are_strict() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("same.zip");
    fs::write(&path, stored_zip(&[("a.txt", b"one"), ("a.txt", b"two")])).unwrap();
    let job = Job::new();
    let archive = Archive::open(&path, &OpenOptions::default(), &job).unwrap();
    let output = directory.path().join("out");
    let strict = ExtractOptions::default().with_strict_names();
    let error = archive.extract(&output, &strict, &job).unwrap_err();
    assert_eq!(error.code(), ErrorCode::InvalidArgument, "{error:?}");
    assert!(!output.exists());
    let summary = archive
        .extract(&output, &ExtractOptions::default(), &job)
        .unwrap();
    assert_eq!(summary.files_written, 2);
    let [changed] = &summary.changed_names[..] else {
        panic!("{summary:?}");
    };
    assert_eq!((&*changed.path, &*changed.written), ("a.txt", "a (1).txt"));
    assert_eq!(fs::read(output.join("a.txt")).unwrap(), b"one");
    assert_eq!(fs::read(output.join("a (1).txt")).unwrap(), b"two");
    assert_eq!(fs::read_dir(&output).unwrap().count(), 2);
}

#[test]
fn a_wrong_or_missing_password_is_its_own_error() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("secret.txt");
    fs::write(&input, b"secret").unwrap();
    let path = directory.path().join("secret.zip");
    create(
        &[&input],
        &path,
        &CreateOptions::default().with_password("correct horse"),
        &Job::new(),
    )
    .unwrap();
    let job = Job::new();
    let archive = Archive::open(&path, &OpenOptions::default(), &job).unwrap();
    assert!(archive.entries()[0].encrypted);
    let error = archive
        .extract(directory.path().join("a"), &ExtractOptions::default(), &job)
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::PasswordRequired, "{error:?}");
    let error =
        Archive::open(&path, &OpenOptions::default().with_password("wrong"), &job).unwrap_err();
    assert_eq!(error.code(), ErrorCode::WrongPassword, "{error:?}");
    let archive = Archive::open(
        &path,
        &OpenOptions::default().with_password("correct horse"),
        &job,
    )
    .unwrap();
    archive
        .extract(directory.path().join("b"), &ExtractOptions::default(), &job)
        .unwrap();
    assert_eq!(
        fs::read(directory.path().join("b/secret.txt")).unwrap(),
        b"secret"
    );
}

#[test]
fn errors_name_missing_files_and_unknown_entries() {
    let directory = tempfile::tempdir().unwrap();
    let job = Job::new();
    let error = Archive::open(
        directory.path().join("missing.zip"),
        &OpenOptions::default(),
        &job,
    )
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::Io, "{error:?}");
    let path = sample(directory.path(), Format::Zip);
    let archive = Archive::open(&path, &OpenOptions::default(), &job).unwrap();
    let error = archive
        .delete(
            &[arcforge_sdk::EntryId::new(9999)],
            SaveTo::NewFile(&directory.path().join("x.zip")),
            &job,
        )
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::InvalidArgument);
    let not_archive = directory.path().join("plain.txt");
    fs::write(&not_archive, b"just text, not an archive").unwrap();
    let error = Archive::open(&not_archive, &OpenOptions::default(), &job).unwrap_err();
    assert!(
        matches!(
            error.code(),
            ErrorCode::InvalidArchive | ErrorCode::Unsupported
        ),
        "{error:?}"
    );
}

#[test]
fn folder_index_is_a_frozen_directory_tree_with_bidirectional_entry_ids() {
    use arcforge_sdk::{FolderId, FolderOmission, FolderPlatform};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("files.zip");
    fs::write(
        &path,
        stored_zip(&[
            ("docs/Notes.txt", b"1234"),
            ("docs/NOTES.txt", b"abcd"),
            ("../outside", b"lost"),
        ]),
    )
    .unwrap();
    let archive = Archive::open(&path, &OpenOptions::default(), &Job::new()).unwrap();
    // Listing needs no payload or source file. The immutable tree lives
    // independently of the archive and its job.
    let tree = archive
        .folder_index(FolderPlatform::Windows, &Job::new())
        .unwrap();
    drop(archive);
    fs::remove_file(&path).unwrap();
    let root = FolderId::ROOT;
    assert_eq!(tree.child_count(root), Some(1));
    let docs = tree.lookup(root, "DOCS").unwrap();
    assert_eq!(tree.child(root, 0), Some(docs));
    assert_eq!(tree.child(root, 1), None);
    assert_eq!(tree.child_count(docs), Some(2));
    let dir = tree.item(docs).unwrap();
    assert!(dir.source.is_none());
    assert_eq!(dir.parent, Some(root));
    assert_eq!(dir.name, "docs");
    let file = tree.lookup(docs, "notes (1).txt").unwrap();
    let row = tree.item(file).unwrap();
    assert!(row.renamed);
    assert_eq!(row.kind, EntryKind::File);
    assert_eq!(row.size, Some(4));
    assert_eq!(row.data_entry, row.source);
    assert_eq!(tree.for_entry(row.source.unwrap()), Some(file));
    assert_eq!(row.source.unwrap().get(), 1);
    assert_eq!(tree.child_count(file), None);
    assert_eq!(tree.lookup(docs, "missing"), None);
    assert_eq!(
        tree.omissions().collect::<Vec<_>>(),
        vec![(arcforge_sdk::EntryId::new(2), FolderOmission::UnsafePath)]
    );
    assert!(FolderId::new(0).is_none());
    assert_eq!(FolderId::new(root.get()), Some(root));
    assert!(tree.item(FolderId::new(usize::MAX).unwrap()).is_none());
}

#[test]
fn folder_index_honors_cancel_deadline_and_the_limit_on_implied_items() {
    use arcforge_sdk::FolderPlatform;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tree.zip");
    fs::write(&path, stored_zip(&[("a/b/c", b"value")])).unwrap();
    let archive = Archive::open(path, &OpenOptions::default(), &Job::new()).unwrap();
    let build = |job: &Job| archive.folder_index(FolderPlatform::Linux, job);
    let cancel = Job::new();
    cancel.cancel();
    assert_eq!(build(&cancel).unwrap_err().code(), ErrorCode::Canceled);
    for limits in [
        Limits::default().with_timeout(std::time::Duration::ZERO),
        Limits::default().with_max_entries(2),
    ] {
        assert_eq!(
            build(&Job::new().with_limits(limits)).unwrap_err().code(),
            ErrorCode::LimitExceeded
        );
    }
    let finished = Arc::new(AtomicBool::new(false));
    let observed = finished.clone();
    let job = Job::new()
        .with_limits(Limits::default().with_max_entries(3))
        .with_progress(move |value| {
            if value.entries_total == 1 && value.entries_done == 1 {
                observed.store(true, Ordering::Relaxed);
            }
        });
    build(&job).unwrap();
    assert!(finished.load(Ordering::Relaxed));
}

#[test]
fn positioned_members_outlive_the_listing_and_enforce_each_requests_limits() {
    use arcforge_sdk::{EntryId, FolderId, FolderPlatform};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("members.zip");
    let abc = stored_zip(&[("a", b"abcdef"), ("b", b"uvwxyz")]);
    fs::write(&path, &abc).unwrap();
    let job = Job::new();
    let archive = Archive::open(&path, &OpenOptions::default(), &job).unwrap();
    let tree = archive.folder_index(FolderPlatform::MacOs, &job).unwrap();
    let id = tree.lookup(FolderId::ROOT, "b").unwrap();
    let entry = tree.item(id).unwrap().data_entry.unwrap();
    let stopped = Job::new();
    stopped.cancel();
    assert_eq!(
        archive.positioned_reads(&stopped).unwrap_err().code(),
        ErrorCode::Canceled
    );
    let session = archive.positioned_reads(&job).unwrap();
    drop(archive);
    drop(tree);
    let budget = Job::new().with_limits(Limits::default().with_max_entries(1));
    let reader = session.open(entry, &budget).unwrap().unwrap();
    assert_eq!(reader.entry_id(), EntryId::new(1));
    assert_eq!(reader.size(), 6);
    drop(session);
    assert_eq!(
        reader.read_at(2, 2, &stopped).unwrap_err().code(),
        ErrorCode::Canceled
    );
    let limited = Job::new().with_limits(Limits::default().with_max_read_bytes(2));
    assert_eq!(
        reader.read_at(0, 3, &limited).unwrap_err().code(),
        ErrorCode::LimitExceeded
    );
    assert_eq!(reader.read_at(4, usize::MAX, &limited).unwrap(), b"yz");
    assert_eq!(reader.read_at(2, 2, &limited).unwrap(), b"wx");
    assert!(reader.read_at(u64::MAX, 19, &limited).unwrap().is_empty());
    fs::rename(&path, dir.path().join("original.zip")).unwrap();
    fs::write(&path, &abc).unwrap();
    assert_eq!(
        reader.read_at(1, 1, &job).unwrap_err().code(),
        ErrorCode::SourceChanged
    );
}

#[test]
fn decoded_cache_reuses_only_requested_bytes_and_obeys_the_job() {
    use arcforge_sdk::{EntryId, Phase};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cached.zip");
    fs::write(&path, stored_zip(&[("a", b"first"), ("b", b"later")])).unwrap();
    let job = Job::new();
    let archive = Archive::open(&path, &OpenOptions::default(), &job).unwrap();
    let mut store = archive.decoded_cache(1, 5, &job).unwrap();
    drop(archive);
    let a = EntryId::new(0);
    let b = EntryId::new(1);
    let stopped = Job::new();
    stopped.cancel();
    assert_eq!(
        store.prepare(&[a], &stopped).unwrap_err().code(),
        ErrorCode::Canceled
    );
    assert_eq!(store.read_at(a, 0, 1, &job).unwrap(), None);
    let saw_progress = Arc::new(AtomicBool::new(false));
    let heard = Arc::clone(&saw_progress);
    let watched = Job::new().with_progress(move |p| {
        if p.phase == Phase::Extracting && p.bytes_done == 5 {
            heard.store(true, Ordering::Relaxed);
        }
    });
    assert_eq!(store.prepare(&[a], &watched).unwrap(), 1);
    assert!(saw_progress.load(Ordering::Relaxed));
    assert_eq!((store.files(), store.bytes()), (1, 5));
    let small = Job::new().with_limits(Limits::default().with_max_read_bytes(2));
    assert_eq!(store.prepare(&[a], &small).unwrap(), 0);
    assert_eq!(
        store.read_at(a, 0, 5, &small).unwrap_err().code(),
        ErrorCode::LimitExceeded
    );
    assert_eq!(store.read_at(a, 3, 5, &small).unwrap().unwrap(), b"st");
    assert_eq!(
        store.read_at(a, u64::MAX, 5, &small).unwrap(),
        Some(Vec::new())
    );
    assert_eq!(
        store.prepare(&[a, b], &job).unwrap_err().code(),
        ErrorCode::LimitExceeded
    );
    assert_eq!(store.prepare(&[b], &job).unwrap(), 1);
    assert_eq!(store.read_at(a, 1, 1, &job).unwrap(), None);
    assert_eq!(store.read_at(b, 1, 3, &job).unwrap().unwrap(), b"ate");
    assert_eq!(
        store.read_at(b, 1, 3, &stopped).unwrap_err().code(),
        ErrorCode::Canceled
    );
    store.clear();
    assert_eq!((store.files(), store.bytes()), (0, 0));
    fs::rename(&path, dir.path().join("moved.zip")).unwrap();
    assert_eq!(
        store.prepare(&[a], &job).unwrap_err().code(),
        ErrorCode::SourceChanged
    );
}

#[test]
fn decoded_cache_misses_are_still_subject_to_the_read_limits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("miss.zip");
    fs::write(&path, stored_zip(&[("a", b"first")])).unwrap();
    let job = Job::new();
    let archive = Archive::open(&path, &OpenOptions::default(), &job).unwrap();
    let mut store = archive.decoded_cache(1, 5, &job).unwrap();
    for limits in [
        Limits::default().with_timeout(std::time::Duration::ZERO),
        Limits::default().with_max_entries(0),
    ] {
        let limited = Job::new().with_limits(limits);
        let result = store.read_at(arcforge_sdk::EntryId::new(0), 0, 1, &limited);
        assert_eq!(result.unwrap_err().code(), ErrorCode::LimitExceeded);
    }
}

#[test]
fn decoded_cache_a_failed_read_does_not_promote_the_slot() {
    use arcforge_sdk::EntryId;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("order.zip");
    fs::write(
        &path,
        stored_zip(&[("a", b"aaa"), ("b", b"bbb"), ("c", b"ccc")]),
    )
    .unwrap();
    let job = Job::new();
    let archive = Archive::open(&path, &OpenOptions::default(), &job).unwrap();
    let mut store = archive.decoded_cache(2, 6, &job).unwrap();
    let [a, b, c] = [0, 1, 2].map(EntryId::new);
    store.prepare(&[a, b], &job).unwrap();
    let short = Job::new().with_limits(Limits::default().with_max_read_bytes(1));
    assert_eq!(
        store.read_at(a, 0, 3, &short).unwrap_err().code(),
        ErrorCode::LimitExceeded
    );
    store.prepare(&[c], &job).unwrap();
    assert_eq!(store.read_at(a, 0, 1, &job).unwrap(), None);
    assert_eq!(store.read_at(b, 0, 1, &job).unwrap().unwrap(), b"b");
    store.prepare(&[a], &job).unwrap();
    assert_eq!(store.read_at(c, 0, 1, &job).unwrap(), None);
}
