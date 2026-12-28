use super::super::tar::{TarVariant, TarWriteOptions};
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

/// Each Deflate level writes its entries with the encoder the level table
/// gives it (#875): miniz_oxide's bytes, as one call writes them, or
/// zlib-rs's at the level the table names.
#[test]
fn each_deflate_level_writes_entries_with_its_encoder() {
    use std::io::Read as _;

    use crate::archive::stream::{DeflateBackend, zip_deflate_way};

    let scratch = scratch();
    // One read of the writer's 64 KiB chunks: text, then bytes that do not
    // compress.
    let mut state = 0x9e37_79b9_u32;
    let data: Vec<u8> = (0..60_000_usize)
        .map(|index| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            if index < 45_000 {
                b"each level has its encoder\n"[index % 27]
            } else {
                state as u8
            }
        })
        .collect();
    let source = scratch.directory.join("levels.txt");
    write_file(&source, &data, Some(1_700_000_000));
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(&[source], &InputLimits::default(), &cancel).unwrap();
    for level in 1..=9_u8 {
        let destination = scratch.directory.join(format!("level-{level}.zip"));
        create_archive(
            &plan,
            &destination,
            &CreateOptions {
                compression: CreateCompression::Deflate { level },
                ..CreateOptions::default()
            },
            &StreamLimits::default(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        let way = zip_deflate_way(u32::from(level));
        let expected = match way.backend {
            DeflateBackend::MinizOxide => miniz_oxide::deflate::compress_to_vec(&data, way.level),
            DeflateBackend::ZlibRs => {
                let mut encoder = flate2::write::DeflateEncoder::new(
                    Vec::new(),
                    flate2::Compression::new(u32::from(way.level)),
                );
                encoder.write_all(&data).unwrap();
                encoder.finish().unwrap()
            }
        };
        let mut archive = zip::ZipArchive::new(File::open(&destination).unwrap()).unwrap();
        let index = archive.index_for_name("levels.txt").unwrap();
        let mut raw = Vec::new();
        let mut entry = archive.by_index_raw(index).unwrap();
        assert_eq!(entry.compression(), zip::CompressionMethod::Deflated);
        entry.read_to_end(&mut raw).unwrap();
        drop(entry);
        assert!(raw == expected, "level {level}: {way:?}");
        let mut back = Vec::new();
        archive
            .by_name("levels.txt")
            .unwrap()
            .read_to_end(&mut back)
            .unwrap();
        assert!(back == data, "level {level}");
    }
}

#[cfg(unix)]
#[test]
fn create_review_distinguishes_source_permissions_from_the_zip_mode() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = scratch();
    let source = scratch.directory.join("reviewed.txt");
    write_file(&source, b"non-executable test data", None);
    fs::set_permissions(&source, fs::Permissions::from_mode(0o4755)).unwrap();
    let source_mode = fs::metadata(&source).unwrap().permissions().mode() & 0o7777;
    assert_eq!(source_mode & 0o777, 0o755);
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(&[source], &InputLimits::default(), &cancel).unwrap();
    let item = &plan.preview().items[0];
    let metadata = serde_json::to_value(item).unwrap();
    assert_eq!(metadata["metadata"]["disk_mode"], 0o755);
    assert_eq!(metadata["metadata"]["permissions"]["source"], "posix_mode");
    assert_eq!(metadata["metadata"]["permissions"]["mode"], source_mode);
    let description = item.metadata_description().unwrap();
    if source_mode != 0o755 {
        assert!(
            description.contains(&format!("Disk mode {source_mode:04o}")),
            "{description}"
        );
    }
    let expected = if source_mode == 0o755 {
        "Keep disk mode 0755"
    } else {
        "ZIP mode 0755"
    };
    assert!(description.contains(expected), "{description}");

    let destination = scratch.directory.join("safe.zip");
    let created = create_archive(
        &plan,
        &destination,
        &CreateOptions::default(),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let mut zip = zip::ZipArchive::new(File::open(created.snapshot.path()).unwrap()).unwrap();
    assert_eq!(
        zip.by_name("reviewed.txt").unwrap().unix_mode().unwrap() & 0o7777,
        0o755
    );
    assert_eq!(created.snapshot.entries[0].posix_permissions, Some(0o755));
}

#[cfg(windows)]
#[test]
fn creation_marks_windows_read_only_inputs_with_portable_zip_permissions() {
    let scratch = scratch();
    let source = scratch.directory.join("read-only.txt");
    write_file(&source, b"read-only input", None);
    let original_permissions = fs::metadata(&source).unwrap().permissions();
    let mut read_only = original_permissions.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&source, read_only).unwrap();
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(
        std::slice::from_ref(&source),
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    let destination = scratch.directory.join("portable.zip");
    let result = create_archive(
        &plan,
        &destination,
        &CreateOptions::default(),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    );
    assert!(fs::metadata(&source).unwrap().permissions().readonly());
    fs::set_permissions(&source, original_permissions).unwrap();
    let created = result.unwrap();
    assert_eq!(created.snapshot.entries[0].posix_permissions, Some(0o444));
    let mut archive = zip::ZipArchive::new(File::open(destination).unwrap()).unwrap();
    let entry = archive.by_name("read-only.txt").unwrap();
    assert_eq!(entry.system(), zip::System::Unix);
    assert_eq!(entry.unix_mode().unwrap() & 0o7777, 0o444);
    let central = usize::try_from(entry.central_header_start()).unwrap();
    let bytes = fs::read(created.snapshot.path()).unwrap();
    assert_ne!(bytes[central + 38] & 1, 0, "DOS read-only bit");
}

#[test]
fn a_permission_change_after_metadata_review_is_stored_and_named() {
    let cases: &[bool] = if cfg!(unix) { &[false, true] } else { &[false] };
    for &directory in cases {
        let scratch = scratch();
        let source = scratch.directory.join("reviewed");
        if directory {
            fs::create_dir(&source).unwrap();
        } else {
            write_file(&source, b"reviewed data", Some(1_700_000_000));
        }
        let cancel = CancellationToken::new();
        let plan = plan_new_archive_inputs(
            std::slice::from_ref(&source),
            &InputLimits::default(),
            &cancel,
        )
        .unwrap();
        let destination = scratch.directory.join("new.zip");
        let permissions = fs::metadata(&source).unwrap().permissions();
        assert!(!permissions.readonly());
        let mut changed = permissions.clone();
        changed.set_readonly(true);
        fs::set_permissions(&source, changed).unwrap();
        let result = create_archive(
            &plan,
            &destination,
            &CreateOptions::default(),
            &StreamLimits::default(),
            &cancel,
            &mut |_| {},
        );
        fs::set_permissions(&source, permissions).unwrap();

        let created = result.unwrap();
        assert_eq!(created.report.changed().count(), 1);
        let mode = created.snapshot.entries[0].posix_permissions.unwrap();
        assert_eq!(mode & 0o222, 0, "{mode:o}");
    }
}

#[test]
fn a_reviewed_folder_can_contain_the_new_zip() {
    let scratch = scratch();
    let source = scratch.directory.join("reviewed");
    fs::create_dir(&source).unwrap();
    write_file(&source.join("notes.txt"), b"reviewed contents", None);
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(
        std::slice::from_ref(&source),
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    let destination = source.join("new.zip");
    let archive = create_archive(
        &plan,
        &destination,
        &CreateOptions::default(),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();

    let paths: Vec<_> = archive
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert_eq!(paths, ["reviewed/", "reviewed/notes.txt"]);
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
fn a_disk_time_that_the_dos_fields_cannot_hold_gets_the_nearest_one() {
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
            // 1 January 1980.
            dos_seconds: Some(315_532_800),
        }
    );
    assert_eq!(
        saved.snapshot.entry(1).unwrap().modified_time,
        ModifiedTime {
            utc_seconds: Some(late_seconds as i64),
            // 31 December 2107, 23:59:58.
            dos_seconds: Some(4_354_819_198),
        }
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
    // The exact time, and not the nearest one of the DOS fields.
    assert_eq!(
        reopened.entry(1).unwrap().modified.as_deref(),
        Some("2200-01-01 00:00:00 UTC")
    );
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
fn a_changed_input_is_packed_as_it_is_and_cancellation_leaves_the_destination_absent() {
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
    let created =
        create_archive(&staged, &output, &options, &limits, &cancel, &mut |_| {}).unwrap();
    assert_eq!(created.report.changed().collect::<Vec<_>>(), ["payload"]);
    assert_eq!(created.snapshot.entries[0].size, changed.len() as u64);
    drop(created);
    fs::remove_file(&output).unwrap();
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

/// A tree with the folder `a`, holding two files, and a file after it.
fn folder_tree(root: &Path) {
    fs::create_dir_all(root.join("a")).unwrap();
    fs::write(root.join("a/x.txt"), b"first").unwrap();
    fs::write(root.join("a/y.txt"), b"second").unwrap();
    fs::write(root.join("b.txt"), b"third").unwrap();
}

/// Move the folder `a` away and put another in its place that holds the
/// same files, linked: every file is still the one planned.
fn replace_folder_with_links(root: &Path) -> std::io::Result<()> {
    fs::rename(root.join("a"), root.join("moved"))?;
    fs::create_dir(root.join("a"))?;
    for name in ["x.txt", "y.txt"] {
        fs::hard_link(root.join("moved").join(name), root.join("a").join(name))?;
    }
    Ok(())
}

#[test]
fn a_folder_replaced_after_planning_is_named() {
    let tar = CreateFormat::Tar(TarWriteOptions {
        variant: TarVariant::Pax,
        compression: None,
    });
    for (name, format) in [("new.zip", CreateFormat::Zip), ("new.tar", tar)] {
        // Replaced before the writer comes to it, and while the writer
        // reads the files in it: after the folder's own entry.
        for replaced_after in [0, 2] {
            let scratch = scratch();
            let root = scratch.directory.join("root");
            folder_tree(&root);
            let cancel = CancellationToken::new();
            let plan = plan_new_archive_inputs(
                std::slice::from_ref(&root),
                &InputLimits::default(),
                &cancel,
            )
            .unwrap();
            let names: Vec<_> = plan.staged().map(|(name, _)| name.to_owned()).collect();
            assert_eq!(
                names,
                [
                    "root/",
                    "root/a/",
                    "root/a/x.txt",
                    "root/a/y.txt",
                    "root/b.txt"
                ],
                "the plan lists a folder before what it holds"
            );
            let output = scratch.directory.join(name);
            let options = CreateOptions {
                format,
                ..CreateOptions::default()
            };
            let mut replaced = None;
            let result = create_archive(
                &plan,
                &output,
                &options,
                &StreamLimits::default(),
                &cancel,
                &mut |sample| {
                    if replaced.is_none()
                        && sample.phase == CreatePhase::Writing
                        && sample.entries_done == replaced_after
                    {
                        replaced = Some(replace_folder_with_links(&root));
                    }
                },
            );
            let replaced = replaced.expect("the writer reported its progress");
            // On Windows a folder the writer is reading cannot be moved,
            // and the archive holds the planned files.
            if cfg!(windows) && replaced_after > 0 {
                assert!(replaced.is_err(), "{name}: {replaced:?}");
                assert_eq!(result.unwrap().report.files, 3, "{name}");
                continue;
            }
            replaced.unwrap();
            let report = result.unwrap().report;
            let changed: Vec<_> = report.changed().collect();
            assert!(
                changed.contains(&"root/a/"),
                "{name} after {replaced_after}: {changed:?}"
            );
            assert_eq!(report.files, 3, "{name} after {replaced_after}");
        }
    }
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

/// Free names are given to all archives of a plan at once.
#[test]
fn a_batch_takes_other_names_that_are_plain_and_not_the_same() {
    use crate::archive::{
        BatchOutput, CreateOptions, InputLimits, create_archive_batch, plan_create_batch,
    };
    let fixture = TempArchive::new(b"alpha");
    let files = ["a.txt", "b.txt"].map(|name| fixture.directory.join(name));
    for file in &files {
        fs::write(file, b"notes").unwrap();
    }
    let cancel = CancellationToken::new();
    let limits = StreamLimits::default();
    let input_limits = InputLimits::from(&limits);
    let plan = plan_create_batch(&files, BatchOutput::Zip, None, &input_limits, &cancel).unwrap();
    let renamed = |at, name: &str| plan.renamed(&[(at, name.to_owned())].into());
    for (at, name) in [
        (0, ""),
        (0, ".."),
        (0, "../a.zip"),
        (0, "folder/a.zip"),
        (0, "b.txt.zip"),
        (0, "B.TXT.zip"),
        (2, "c.zip"),
    ] {
        assert!(renamed(at, name).is_err(), "{at} {name:?}");
    }
    let destination = fixture.directory.join("destination");
    fs::create_dir(&destination).unwrap();
    create_archive_batch(
        &renamed(0, "a.txt (1).zip").unwrap(),
        &destination,
        &CreateOptions::default(),
        &limits,
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let mut written: Vec<_> = fs::read_dir(&destination)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    written.sort();
    assert_eq!(written, ["a.txt (1).zip", "b.txt.zip"]);
}

#[test]
fn separate_creation_checks_all_destinations_and_reports_verified_partial_output() {
    use crate::archive::{
        BatchOutput, CreateOptions, CreatePhase, InputLimits, create_archive_batch,
        plan_create_batch,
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
        BatchOutput::Zip,
        None,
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
        BatchOutput, CreateOptions, InputLimits, create_archive_batch, plan_create_batch, provider,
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
    let plan = plan_create_batch(
        &[a, b],
        BatchOutput::Zip,
        None,
        &InputLimits::from(&limits),
        &cancel,
    )
    .unwrap();
    let probe = provider::new_zip_destination(&fixture.directory.join("probe.zip")).unwrap();
    let (output, consumed) = provider::create_zip_at(
        &plan.archives()[0].inputs,
        &probe,
        &options,
        None,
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

/// A ZIP whose link reported an error but exists is one of the batch's
/// archives: Separate Outputs reports it and goes on (#227).
#[test]
fn separate_creation_keeps_a_zip_whose_link_reply_was_lost() {
    use crate::archive::{
        BatchOutput, CreateOptions, InputLimits, create_archive_batch, plan_create_batch,
    };
    let fixture = TempArchive::new(b"other");
    let a = fixture.directory.join("a.txt");
    let b = fixture.directory.join("b.txt");
    let destination = fixture.directory.join("destination");
    fs::create_dir(&destination).unwrap();
    fs::write(&a, b"first").unwrap();
    fs::write(&b, b"second").unwrap();
    let cancel = CancellationToken::new();
    let limits = StreamLimits::default();
    let plan = plan_create_batch(
        &[a, b],
        BatchOutput::Zip,
        None,
        &InputLimits::from(&limits),
        &cancel,
    )
    .unwrap();
    provider::lose_next_link_reply();
    let created = create_archive_batch(
        &plan,
        &destination,
        &CreateOptions::default(),
        &limits,
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let published: Vec<_> = created
        .archives
        .iter()
        .map(|report| PathBuf::from(&report.destination))
        .collect();
    assert_eq!(
        published,
        [destination.join("a.txt.zip"), destination.join("b.txt.zip")]
    );
    for path in &published {
        let opened = open_archive(
            path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
        )
        .unwrap();
        assert_eq!(opened.entries.len(), 1);
    }
}

#[cfg(unix)]
#[test]
fn separate_creation_reports_publication_time_paths_after_destination_moves() {
    use crate::archive::{
        BatchOutput, CreateOptions, CreatePhase, InputLimits, create_archive_batch,
        plan_create_batch,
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
    let plan = plan_create_batch(
        &[a, b],
        BatchOutput::Zip,
        None,
        &InputLimits::from(&limits),
        &cancel,
    )
    .unwrap();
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
