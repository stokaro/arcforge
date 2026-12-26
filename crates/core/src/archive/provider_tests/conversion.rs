use super::*;
use crate::archive::free_space::test_space;

fn options() -> ConversionOptions {
    ConversionOptions {
        format: ConversionFormat::Tar,
        consent: ConversionConsent::default(),
    }
}

fn source(cancel: &CancellationToken) -> (TempArchive, ArchiveSnapshot) {
    let file = zip_fixture(
        &[EntryFixture::stored(b"note.txt", b"archive contents")],
        b"",
    );
    let file = TempArchive::new(&file.bytes);
    let snapshot = open_archive(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        cancel,
    )
    .unwrap();
    (file, snapshot)
}

#[test]
fn cancel_after_output_verification_leaves_source_and_destination_untouched() {
    let cancel = CancellationToken::new();
    let (source, snapshot) = source(&cancel);
    let original = fs::read(&source.path).unwrap();
    let output = source.directory.join("canceled.tar");
    let error = convert_archive(
        &snapshot,
        &output,
        options(),
        &ExtractionLimits::default(),
        &cancel,
        &mut |at| {
            if matches!(at, ConversionProgress::Publishing) {
                cancel.cancel();
            }
        },
    )
    .unwrap_err();
    assert_eq!(error, ArchiveError::Cancelled);
    assert!(!output.exists());
    assert_eq!(fs::read(&source.path).unwrap(), original);
    assert_eq!(fs::read_dir(&source.directory).unwrap().count(), 1);
}

#[test]
fn conversion_revalidates_the_source_after_encoding() {
    let cancel = CancellationToken::new();
    let (source, snapshot) = source(&cancel);
    let output = source.directory.join("changed.tar");
    let mut source_changed = false;
    let error = convert_archive(
        &snapshot,
        &output,
        options(),
        &ExtractionLimits::default(),
        &cancel,
        &mut |at| {
            if matches!(at, ConversionProgress::Publishing) {
                let mut file = OpenOptions::new().append(true).open(&source.path).unwrap();
                file.write_all(b"changed by another process").unwrap();
                source_changed = true;
            }
        },
    )
    .unwrap_err();
    assert!(source_changed);
    assert_eq!(error, ArchiveError::SourceChanged);
    assert!(!output.exists());
    assert!(
        fs::read(&source.path)
            .unwrap()
            .ends_with(b"changed by another process")
    );
}

#[test]
fn conversion_cannot_replace_a_destination_created_during_encoding() {
    let cancel = CancellationToken::new();
    let (source, snapshot) = source(&cancel);
    let original = fs::read(&source.path).unwrap();
    let output = source.directory.join("claimed.tar");
    let error = convert_archive(
        &snapshot,
        &output,
        options(),
        &ExtractionLimits::default(),
        &cancel,
        &mut |at| {
            if matches!(at, ConversionProgress::Publishing) {
                fs::write(&output, b"created by another writer").unwrap();
            }
        },
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::DestinationExists(_)));
    assert_eq!(fs::read(output).unwrap(), b"created by another writer");
    assert_eq!(fs::read(&source.path).unwrap(), original);
}

#[test]
fn conversion_refuses_a_spool_without_free_space() {
    let cancel = CancellationToken::new();
    let (source, snapshot) = source(&cancel);
    let original = fs::read(&source.path).unwrap();
    let output = source.directory.join("full.tar");
    let _reset = test_space::set(0);
    let error = convert_archive(
        &snapshot,
        &output,
        options(),
        &ExtractionLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(
        error,
        ArchiveError::SpoolSpace { folder, available: 0, needed: Some(16), .. }
            if Path::new(&folder) == crate::archive::temporary::recovery_root().unwrap()
    ));
    assert!(!output.exists());
    assert_eq!(fs::read(&source.path).unwrap(), original);
}

#[test]
fn conversion_names_the_temporary_volume_when_space_runs_out_during_decoding() {
    let cancel = CancellationToken::new();
    let original = zip_fixture(
        &[
            EntryFixture::stored(b"a.txt", b"first file"),
            EntryFixture::stored(b"b.txt", b"second file"),
        ],
        b"",
    )
    .bytes;
    let source = TempArchive::new(&original);
    let snapshot = open_archive(
        &source.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &cancel,
    )
    .unwrap();
    let output = source.directory.join("interrupted.tar");
    let _reset = test_space::set(u64::MAX);
    let error = convert_archive(
        &snapshot,
        &output,
        options(),
        &ExtractionLimits::default(),
        &cancel,
        &mut |at| {
            if matches!(at, ConversionProgress::Decoding { done: 0, .. }) {
                test_space::replace(0);
            }
        },
    )
    .unwrap_err();
    assert!(matches!(
        error,
        ArchiveError::SpoolSpace { folder, available: 0, needed: None, .. }
            if Path::new(&folder) == crate::archive::temporary::recovery_root().unwrap()
    ));
    assert!(!output.exists());
    assert_eq!(fs::read(&source.path).unwrap(), original);
}

#[test]
fn conversion_reports_the_recovery_path_if_the_public_link_is_taken() {
    let cancel = CancellationToken::new();
    let (source, snapshot) = source(&cancel);
    let output = source.directory.join("taken.tar");
    provider::INTRUDE_AFTER_LINK.with(|hook| {
        hook.set(Some(|target: &Path| {
            let other = target.with_file_name("other.tmp");
            fs::write(&other, b"created by another writer").unwrap();
            fs::rename(other, target).unwrap();
        }));
    });
    let outcome = convert_archive(
        &snapshot,
        &output,
        options(),
        &ExtractionLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let retained = fs::read_dir(&source.directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".arcforge-save-")
        })
        .unwrap()
        .join("archive.zip");
    assert!(retained.is_file());
    assert!(outcome.written.post_commit_warnings.iter().any(|warning| {
        warning.contains("no longer holds it") && warning.contains(retained.to_str().unwrap())
    }));
    assert_eq!(fs::read(output).unwrap(), b"created by another writer");
}

#[test]
fn conversions_reject_a_second_writer_to_the_same_directory_and_name() {
    let cancel = CancellationToken::new();
    let (source, snapshot) = source(&cancel);
    let output = source.directory.join("same.tar");
    let other_path = source.directory.join(".").join("Same.tar");
    let mut conflicting = None;
    let result = convert_archive(
        &snapshot,
        &output,
        options(),
        &ExtractionLimits::default(),
        &cancel,
        &mut |at| {
            if matches!(at, ConversionProgress::Publishing) {
                conflicting = Some(convert_archive(
                    &snapshot,
                    &other_path,
                    options(),
                    &ExtractionLimits::default(),
                    &cancel,
                    &mut |_| {},
                ));
            }
        },
    )
    .unwrap();
    assert!(
        matches!(conflicting, Some(Err(ArchiveError::Unsupported(reason)))
        if reason.contains("another conversion"))
    );
    assert_eq!(result.written.files, 1);
    assert!(output.exists());
}

/// The new archive has the names of the source, also those that a disk
/// cannot hold or takes for one. Only a path that an entry before it has
/// needs another one, and the review and the report list it (#1059).
#[test]
fn a_conversion_keeps_the_names_that_no_disk_has_to_hold() {
    let long = "n".repeat(300);
    let names = [
        "What now?.txt",
        "aux",
        "Readme",
        "README",
        "note:stream",
        "end. ",
        "a?/same.txt",
        "a?/same.txt",
        &long,
    ];
    let entries = names.map(|name| EntryFixture::stored(name.as_bytes(), name.as_bytes()));
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let cancel = CancellationToken::new();
    let open = |path: &Path| {
        open_archive(
            path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
        )
        .unwrap()
    };
    let snapshot = open(&file.path);
    let mut wanted = names.map(str::to_owned);
    wanted[7] = "a?/same (1).txt".into();
    for (format, name) in [
        (ConversionFormat::Zip, "new.zip"),
        (ConversionFormat::SevenZip, "new.7z"),
        (ConversionFormat::Tar, "new.tar"),
    ] {
        let output = file.directory.join(name);
        let report = convert_archive(
            &snapshot,
            &output,
            ConversionOptions {
                format,
                consent: ConversionConsent::default(),
            },
            &ExtractionLimits::default(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        let [changed] = &report.review.changed_names[..] else {
            panic!("{name}: {:?}", report.review.changed_names);
        };
        assert_eq!((changed.entry_id, &*changed.path), (Some(7), names[7]));
        assert_eq!(changed.written, wanted[7], "{name}");
        assert_eq!(changed.problem, NameProblem::Taken, "{name}");
        let converted = open(&output);
        for (wanted, stored) in wanted.iter().zip(names) {
            let entry = converted
                .entries
                .iter()
                .find(|entry| entry.name.display == *wanted)
                .unwrap_or_else(|| panic!("{name} has no {wanted}"));
            let preview = preview_entry(&converted, entry.id, &ArchiveLimits::default(), &cancel);
            assert_eq!(preview.unwrap().bytes, stored.as_bytes(), "{name}");
        }
    }
}

#[test]
fn a_conversion_counts_the_paths_that_it_makes_relative() {
    let cancel = CancellationToken::new();
    let names = ["/etc/hosts", "d/../up.txt", "C:/w.txt", "d/plain.txt"];
    let entries = names.map(|name| EntryFixture::stored(name.as_bytes(), name.as_bytes()));
    for (count, relative) in [(4, 3), (0, 0)] {
        let entries = if count == 0 {
            &entries[3..]
        } else {
            &entries[..]
        };
        let file = TempArchive::new(&zip_fixture(entries, b"").bytes);
        let output = file.directory.join("converted.tar");
        let report = convert_archive(
            &file.open(),
            &output,
            ConversionOptions {
                format: ConversionFormat::Tar,
                consent: ConversionConsent::default(),
            },
            &ExtractionLimits::default(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.review.relative_paths, relative);
        let paths = report
            .review
            .effects
            .iter()
            .find(|effect| effect.feature == ConversionFeature::Paths)
            .unwrap();
        // It says that the paths stay only when they do.
        assert_eq!(paths.description.contains("keeping"), relative == 0);
        assert_eq!(
            paths.description.contains("Some paths change"),
            relative != 0
        );
        let converted = open_archive(
            &output,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
        )
        .unwrap();
        let written: Vec<_> = (converted.entries.iter())
            .map(|entry| entry.name.display.as_str())
            .collect();
        if relative == 0 {
            assert_eq!(written, ["d/plain.txt"]);
        } else {
            assert_eq!(written, ["etc/hosts", "up.txt", "w.txt", "d/plain.txt"]);
        }
    }
}
