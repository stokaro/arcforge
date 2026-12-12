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
