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
