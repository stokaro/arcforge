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
fn creating_zip_leaves_unavailable_modification_times_unknown() {
    let scratch = scratch();
    let folder = scratch.directory.join("project");
    write_file(&folder.join("report.txt"), b"report", None);
    let first_dos_year = 315_576_000; // January 1, 1980 at noon UTC.
    write_file(&folder.join("dated.txt"), b"dated", Some(first_dos_year));
    let cancel = CancellationToken::new();
    let mut plan = plan_new_archive_inputs(&[folder], &InputLimits::default(), &cancel).unwrap();
    plan.forget_modified_time("project/");
    plan.forget_modified_time("project/report.txt");
    let destination = scratch.directory.join("unknown.zip");
    let saved = create_archive(
        &plan,
        &destination,
        &CreateOptions::default(),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    for name in ["project/", "project/report.txt"] {
        let entry = saved
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == name)
            .unwrap();
        assert_eq!(entry.modified_time, ModifiedTime::default(), "{name}");
        assert!(entry.modified.is_none());
    }
    assert!(
        saved
            .snapshot
            .entries
            .iter()
            .any(|entry| entry.name.display == "project/dated.txt"
                && entry.modified_time.utc_seconds == Some(i64::try_from(first_dos_year).unwrap())
                && entry.modified_time.dos_seconds.is_some())
    );
    assert_absent_dos_dates(&destination, &["project/", "project/report.txt"]);
}

pub(super) fn assert_absent_dos_dates(path: &Path, names: &[&str]) {
    // Check the raw headers and the standalone ZIP reader's interpretation.
    let bytes = fs::read(path).unwrap();
    let mut zip = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
    for name in names {
        let entry = zip.by_name(name).unwrap();
        let local = entry.header_start() as usize;
        let central = entry.central_header_start() as usize;
        assert_eq!(bytes[local + 10..local + 14], [0; 4], "{name}");
        assert_eq!(bytes[central + 12..central + 16], [0; 4], "{name}");
        assert!(entry.last_modified().is_none(), "{name}");
    }
}

#[test]
fn creating_zip_never_clamps_a_disk_time_to_a_dos_boundary() {
    let scratch = scratch();
    let early = scratch.directory.join("early.txt");
    let late = scratch.directory.join("late.txt");
    let early_seconds = 1_000;
    let late_seconds = 7_258_118_400; // January 1, 2200 UTC.
    write_file(&early, b"early", Some(early_seconds));
    write_file(&late, b"late", Some(late_seconds));
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(&[early, late], &InputLimits::default(), &cancel).unwrap();
    let destination = scratch.directory.join("outside-dos.zip");
    let saved = create_archive(
        &plan,
        &destination,
        &CreateOptions::default(),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        saved.snapshot.entry(0).unwrap().modified_time,
        ModifiedTime {
            utc_seconds: Some(1_000),
            dos_seconds: None,
        }
    );
    assert_eq!(
        saved.snapshot.entry(1).unwrap().modified_time,
        ModifiedTime::default()
    );
    let reopened = open_archive(
        &destination,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(
        reopened.entry(0).unwrap().modified.as_deref(),
        Some("1970-01-01 00:16:40 UTC")
    );
    assert!(reopened.entry(1).unwrap().modified.is_none());
    assert_absent_dos_dates(&destination, &["early.txt", "late.txt"]);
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

#[test]
fn separate_creation_checks_all_destinations_and_reports_verified_partial_output() {
    use crate::archive::{
        CreateOptions, CreatePhase, InputLimits, create_archive_batch, plan_create_batch,
    };
    let fixture = TempArchive::new(b"alpha");
    let a = fixture.directory.join("a.txt");
    let b = fixture.directory.join("b.txt");
    let destination = fixture.directory.join("destination");
    fs::write(&a, b"first").unwrap();
    fs::write(&b, b"second").unwrap();
    fs::create_dir(&destination).unwrap();
    let first = destination.join("a.txt.zip");
    let second = destination.join("b.txt.zip");
    let cancel = CancellationToken::new();
    let limits = StreamLimits::default();
    let inputs = plan_create_batch(
        &[a.clone(), b.clone()],
        &InputLimits::from(&limits),
        &cancel,
    )
    .unwrap();
    let options = CreateOptions::default();
    fs::write(&second, b"occupied").unwrap();
    let blocked = create_archive_batch(
        &inputs,
        &destination,
        &options,
        &limits,
        &cancel,
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(blocked, ArchiveError::DestinationExists(_)));
    assert!(!first.exists());
    assert_eq!(fs::read(&second).unwrap(), b"occupied");
    fs::remove_file(&second).unwrap();
    let stopped = create_archive_batch(
        &inputs,
        &destination,
        &options,
        &limits,
        &cancel,
        &mut |sample| {
            if sample.archive == 2 && sample.current.phase == CreatePhase::Writing {
                cancel.cancel();
            }
        },
    )
    .unwrap_err();
    let ArchiveError::CreateBatchIncomplete {
        published,
        cause,
        destination_verified,
    } = stopped
    else {
        panic!("{stopped:?}")
    };
    assert_eq!(*cause, ArchiveError::Cancelled);
    assert!(destination_verified);
    assert_eq!(published.len(), 1);
    assert_eq!(Path::new(&published[0].destination), first);
    assert!(first.is_file());
    assert!(!second.exists());
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
    assert_eq!(fs::read(&a).unwrap(), b"first");
    assert_eq!(fs::read(&b).unwrap(), b"second");
}

#[test]
fn separate_creation_counts_physical_verification_reads_across_outputs() {
    use crate::archive::{
        CreateOptions, InputLimits, create_archive_batch, plan_create_batch, provider,
    };
    let fixture = TempArchive::new(b"other");
    let a = fixture.directory.join("a.txt");
    let b = fixture.directory.join("b.txt");
    let destination = fixture.directory.join("destination");
    fs::create_dir(&destination).unwrap();
    fs::write(&a, b"first").unwrap();
    fs::write(&b, b"later").unwrap();
    let cancel = CancellationToken::new();
    let mut limits = StreamLimits::default();
    let options = CreateOptions::default();
    let plan = plan_create_batch(&[a, b], &InputLimits::from(&limits), &cancel).unwrap();
    let probe = provider::new_zip_destination(&fixture.directory.join("probe.zip")).unwrap();
    let (output, consumed) = provider::create_zip_at(
        &plan.archives()[0].inputs,
        &probe,
        &options,
        &limits,
        std::time::Instant::now(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert!(output.snapshot.path().is_file());
    limits.max_read_bytes = consumed;
    let stopped =
        create_archive_batch(&plan, &destination, &options, &limits, &cancel, &mut |_| {})
            .unwrap_err();
    let ArchiveError::CreateBatchIncomplete {
        published, cause, ..
    } = stopped
    else {
        panic!("{stopped:?}")
    };
    assert!(matches!(*cause, ArchiveError::LimitExceeded(_)));
    assert_eq!(published.len(), 1);
    assert_eq!(
        Path::new(&published[0].destination),
        destination.join("a.txt.zip")
    );
    assert!(!destination.join("b.txt.zip").exists());
}

#[cfg(unix)]
#[test]
fn separate_creation_reports_publication_time_paths_after_destination_moves() {
    use crate::archive::{
        CreateOptions, CreatePhase, InputLimits, create_archive_batch, plan_create_batch,
    };
    let fixture = TempArchive::new(b"other");
    let a = fixture.directory.join("a.txt");
    let b = fixture.directory.join("b.txt");
    let destination = fixture.directory.join("destination");
    let moved = fixture.directory.join("moved");
    fs::write(&a, b"first").unwrap();
    fs::write(&b, b"second").unwrap();
    fs::create_dir(&destination).unwrap();
    let cancel = CancellationToken::new();
    let limits = StreamLimits::default();
    let plan = plan_create_batch(&[a, b], &InputLimits::from(&limits), &cancel).unwrap();
    let mut changed = false;
    let stopped = create_archive_batch(
        &plan,
        &destination,
        &CreateOptions::default(),
        &limits,
        &cancel,
        &mut |sample| {
            if sample.archive == 2 && sample.current.phase == CreatePhase::Writing && !changed {
                changed = true;
                fs::rename(&destination, &moved).unwrap();
                fs::create_dir(&destination).unwrap();
                fs::write(destination.join("a.txt.zip"), b"unrelated").unwrap();
            }
        },
    )
    .unwrap_err();
    let ArchiveError::CreateBatchIncomplete {
        published,
        destination_verified,
        cause,
    } = stopped
    else {
        panic!("{stopped:?}")
    };
    assert_eq!(*cause, ArchiveError::DestinationChanged);
    assert!(!destination_verified);
    assert_eq!(published.len(), 1);
    assert_eq!(
        Path::new(&published[0].destination),
        destination.join("a.txt.zip")
    );
    assert!(moved.join("a.txt.zip").is_file());
    assert_eq!(
        fs::read(destination.join("a.txt.zip")).unwrap(),
        b"unrelated"
    );
    assert!(!moved.join("b.txt.zip").exists());
    assert!(!destination.join("b.txt.zip").exists());
}
