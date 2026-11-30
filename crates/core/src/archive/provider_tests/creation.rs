use super::add_files::write_file;
use super::*;

fn scratch() -> TempArchive {
    let fixture = zip_fixture(&[EntryFixture::stored(b"existing.txt", b"old")], b"");
    TempArchive::new(&fixture.bytes)
}

#[test]
fn creates_a_verified_archive_with_an_empty_folder_and_preserved_input() {
    let scratch = scratch();
    let source = scratch.directory.join("project/report.txt");
    write_file(&source, b"original report", Some(1_700_000_000));
    fs::create_dir(scratch.directory.join("project/empty")).unwrap();
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(
        &[scratch.directory.join("project")],
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    let destination = scratch.directory.join("new.zip");
    let mut progress = Vec::new();
    let created = create_archive(
        &plan,
        &destination,
        &CreateOptions {
            compression: CreateCompression::Stored,
            ..CreateOptions::default()
        },
        &StreamLimits::default(),
        &cancel,
        &mut |sample| progress.push(sample),
    )
    .unwrap();

    assert_eq!(created.snapshot.path(), destination);
    assert_eq!(created.snapshot.capabilities().format.id, "zip");
    assert_eq!(created.report.files, 1);
    assert_eq!(created.report.folders, 2);
    assert_eq!(
        created.report.bytes_written,
        fs::metadata(&destination).unwrap().len()
    );
    assert_eq!(fs::read(&source).unwrap(), b"original report");
    assert_eq!(progress.last().unwrap().phase, CreatePhase::Publishing);
    let entry = created
        .snapshot
        .entries
        .iter()
        .find(|entry| !entry.is_directory)
        .unwrap();
    assert_eq!(entry.name.display, "project/report.txt");
    assert_eq!(entry.modified_time.utc_seconds, Some(1_700_000_000));
    assert_eq!(entry.compression_method, 0);
    let mut archive = zip::ZipArchive::new(File::open(destination).unwrap()).unwrap();
    assert!(archive.by_name("project/empty/").unwrap().is_dir());
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut archive.by_name("project/report.txt").unwrap(),
        &mut bytes,
    )
    .unwrap();
    assert_eq!(bytes, b"original report");
}

#[test]
fn creates_an_empty_archive_and_refuses_to_overwrite() {
    let scratch = scratch();
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(&[], &InputLimits::default(), &cancel).unwrap();
    let limits = StreamLimits::default();
    let options = CreateOptions::default();
    let create =
        |destination| create_archive(&plan, destination, &options, &limits, &cancel, &mut |_| {});
    let output = scratch.directory.join("empty.zip");
    let created = create(&output).unwrap();
    assert!(created.snapshot.entries.is_empty());
    let old = fs::read(&output).unwrap();
    assert!(matches!(
        create(&output),
        Err(ArchiveError::DestinationExists(_))
    ));
    assert_eq!(fs::read(output).unwrap(), old);
}

#[test]
fn changed_input_and_cancellation_leave_the_destination_absent() {
    let scratch = scratch();
    let input = scratch.directory.join("payload");
    write_file(&input, &[42; 160_000], None);
    let cancel = CancellationToken::new();
    let plan = || {
        plan_new_archive_inputs(
            std::slice::from_ref(&input),
            &InputLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap()
    };
    let output = scratch.directory.join("never.zip");
    let options = CreateOptions::default();
    let limits = StreamLimits::default();
    let staged = plan();
    let changed = [7; 100_000];
    fs::write(&input, changed).unwrap();
    let failed = create_archive(&staged, &output, &options, &limits, &cancel, &mut |_| {});
    assert!(matches!(failed, Err(ArchiveError::InputUnavailable { .. })));
    let stopped = create_archive(
        &plan(),
        &output,
        &options,
        &limits,
        &cancel,
        &mut |sample| {
            if sample.phase == CreatePhase::Writing && sample.bytes_done > 0 {
                cancel.cancel();
            }
        },
    );
    assert!(matches!(stopped, Err(ArchiveError::Cancelled)));
    assert!(!output.exists());
    assert_eq!(fs::read(&input).unwrap(), changed);
    assert!(fs::read_dir(&scratch.directory).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".arcforge-save-")
    }));
}

#[test]
fn creation_checks_destination_identity_before_publishing() {
    let scratch = scratch();
    let output = scratch.directory.join("new.zip");
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(&[], &InputLimits::default(), &cancel).unwrap();
    let result = create_archive(
        &plan,
        &output,
        &CreateOptions::default(),
        &StreamLimits::default(),
        &cancel,
        &mut |progress| {
            if progress.phase == CreatePhase::Publishing {
                fs::write(&output, b"another process wrote first").unwrap();
            }
        },
    );
    assert!(matches!(result, Err(ArchiveError::DestinationExists(_))));
    assert_eq!(fs::read(output).unwrap(), b"another process wrote first");
}
