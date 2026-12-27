//! Files that change while a new archive is written (#1154): the archive is
//! written, and the report names each of them.

use std::collections::{BTreeMap, BTreeSet};

use super::super::rar::RarWriteOptions;
use super::super::sevenz::SevenZipWriteOptions;
use super::super::stream::{StreamFormat, StreamWriteOptions};
use super::super::tar::{TarVariant, TarWriteOptions, create_tar_report};
use super::super::wim::WimWriteOptions;
use super::no_hard_links::plan;
use super::*;
use crate::archive::{
    CreatePhase, CreateProgress, CreateReport, InputSkip, VolumeKind, VolumeOptions,
    create_archive_files,
};

fn formats() -> Vec<(&'static str, CreateOptions)> {
    let of = |format| CreateOptions {
        format,
        ..CreateOptions::default()
    };
    let solid = SevenZipWriteOptions {
        solid: true,
        ..SevenZipWriteOptions::level(1)
    };
    let tar = |compression| {
        CreateFormat::Tar(TarWriteOptions {
            variant: TarVariant::Pax,
            compression,
        })
    };
    let gzip = StreamWriteOptions {
        format: StreamFormat::Gzip,
        level: 1,
    };
    vec![
        ("a.zip", of(CreateFormat::Zip)),
        ("a.tar", of(tar(None))),
        ("a.tar.gz", of(tar(Some(gzip)))),
        (
            "a.7z",
            of(CreateFormat::SevenZip(SevenZipWriteOptions::level(1))),
        ),
        ("solid.7z", of(CreateFormat::SevenZip(solid))),
        ("a.rar", of(CreateFormat::Rar(RarWriteOptions::default()))),
        ("a.wim", of(CreateFormat::Wim(WimWriteOptions::default()))),
        ("a.cab", of(CreateFormat::Cab)),
        (
            "parts.zip",
            CreateOptions {
                volumes: Some(VolumeOptions {
                    size: crate::archive::MIN_VOLUME_SIZE,
                    kind: VolumeKind::Numbered,
                }),
                ..CreateOptions::default()
            },
        ),
    ]
}

fn create(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreateReport, ArchiveError> {
    create_archive_files(
        inputs,
        destination,
        options,
        None,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        progress,
    )
    .map(|created| created.report)
}

/// The bytes of each file in the archive that `report` tells of.
fn contents(report: &CreateReport) -> BTreeMap<String, Vec<u8>> {
    let path = report.volumes.first().cloned();
    let path = path.unwrap_or_else(|| PathBuf::from(&report.destination));
    let snapshot = open_archive(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let out = path.with_extension(format!("{}-out", NEXT_TEMP.fetch_add(1, Ordering::Relaxed)));
    extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &out,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let mut found = BTreeMap::new();
    let mut folders = vec![out.clone()];
    while let Some(folder) = folders.pop() {
        for item in fs::read_dir(folder).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(&out).unwrap().to_str().unwrap();
                found.insert(name.replace('\\', "/"), fs::read(&path).unwrap());
            }
        }
    }
    found
}

fn left_out(report: &CreateReport) -> BTreeMap<&str, &InputSkip> {
    let items = report.left_out.iter();
    items
        .map(|item| (item.path.as_str(), &item.reason))
        .collect()
}

fn append(path: &Path, bytes: &[u8]) {
    let mut file = OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(bytes).unwrap();
}

/// Noise that no format makes smaller than the parts of a set.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect()
}

#[test]
fn what_changes_after_the_plan_is_packed_as_it_is_then() {
    let place = TempArchive::new(b"");
    for (name, options) in formats() {
        let root = place.directory.join(format!("{name} input/in"));
        fs::create_dir_all(root.join("gone")).unwrap();
        for file in [
            "calm", "grown", "shorter", "replaced", "deleted", "gone/a", "z",
        ] {
            fs::write(
                root.join(file),
                format!("the first text of {file}\n").repeat(20),
            )
            .unwrap();
        }
        fs::write(root.join("noise"), noise(150_000)).unwrap();
        let inputs = plan(std::slice::from_ref(&root));
        append(&root.join("grown"), b"one more line\n");
        fs::write(root.join("shorter"), b"short").unwrap();
        fs::write(root.join("new"), b"another file").unwrap();
        fs::rename(root.join("new"), root.join("replaced")).unwrap();
        fs::remove_file(root.join("deleted")).unwrap();
        fs::remove_dir_all(root.join("gone")).unwrap();
        let report = create(&inputs, &place.directory.join(name), &options, &mut |_| {})
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let changed: BTreeSet<&str> = report.changed().collect();
        assert_eq!(
            changed,
            BTreeSet::from(["in/grown", "in/replaced", "in/shorter"]),
            "{name}"
        );
        let left_out = left_out(&report);
        assert_eq!(left_out["in/deleted"], &InputSkip::Missing, "{name}");
        assert_eq!(left_out["in/gone/a"], &InputSkip::Missing, "{name}");
        assert!(!report.is_complete(), "{name}");
        assert_eq!(report.skipped, report.left_out.len(), "{name}");
        let contents = contents(&report);
        let expected: BTreeMap<String, Vec<u8>> =
            ["calm", "grown", "shorter", "replaced", "z", "noise"]
                .map(|file| (format!("in/{file}"), fs::read(root.join(file)).unwrap()))
                .into();
        assert_eq!(contents, expected, "{name}");
        assert_eq!(report.files, expected.len(), "{name}");
    }
}

/// Something writes to a log each time a piece of the archive is written.
#[test]
fn a_file_that_grows_while_it_is_read_is_packed_with_one_length() {
    let place = TempArchive::new(b"");
    for (name, options) in formats() {
        let root = place.directory.join(format!("{name} input/in"));
        fs::create_dir_all(&root).unwrap();
        let first = noise(300_000);
        fs::write(root.join("app.log"), &first).unwrap();
        fs::write(root.join("calm"), b"nothing happens here").unwrap();
        let inputs = plan(std::slice::from_ref(&root));
        let log = root.join("app.log");
        // A running program already has the log open when the archiver
        // arrives. On Windows this exercises sharing with a live writer.
        let mut writer = OpenOptions::new().append(true).open(&log).unwrap();
        let report = create(
            &inputs,
            &place.directory.join(name),
            &options,
            &mut |sample| {
                if sample.phase == CreatePhase::Writing && sample.bytes_done > 0 {
                    writer.write_all(b"another line\n").unwrap();
                }
            },
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(report.left_out.is_empty(), "{name}");
        let contents = contents(&report);
        let packed = &contents["in/app.log"];
        assert!(packed.starts_with(&first), "{name}");
        // A writer may have read all of it before the first line came.
        let changed: Vec<_> = report.changed().collect();
        if changed.is_empty() {
            assert_eq!(packed.len(), first.len(), "{name}");
        } else {
            assert_eq!(changed, ["in/app.log"], "{name}");
        }
        assert!(fs::read(&log).unwrap().starts_with(packed), "{name}");
        assert_eq!(contents["in/calm"], b"nothing happens here", "{name}");
    }
}

/// The file loses its end when a part of it was read. It is read once more.
#[test]
fn a_file_that_gets_shorter_while_it_is_read_is_read_again() {
    let place = TempArchive::new(b"");
    for (name, options) in formats() {
        let root = place.directory.join(format!("{name} input/in"));
        fs::create_dir_all(&root).unwrap();
        let log = root.join("app.log");
        fs::write(&log, noise(400_000)).unwrap();
        fs::write(root.join("calm"), b"nothing happens here").unwrap();
        let inputs = plan(std::slice::from_ref(&root));
        let writer = OpenOptions::new().write(true).open(&log).unwrap();
        let mut cut = false;
        let report = create(
            &inputs,
            &place.directory.join(name),
            &options,
            &mut |sample| {
                if sample.phase == CreatePhase::Writing && sample.bytes_done > 0 && !cut {
                    cut = true;
                    writer.set_len(10).unwrap();
                }
            },
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(cut, "{name}");
        let changed: Vec<_> = report.changed().collect();
        let contents = contents(&report);
        // A writer that read all of it before the cut has it whole.
        let packed = &contents["in/app.log"];
        assert!(packed.len() == 10 || packed.len() == 400_000, "{name}");
        if packed.len() == 10 {
            assert_eq!(changed, ["in/app.log"], "{name}");
        }
        assert_eq!(packed[..], noise(400_000)[..packed.len()], "{name}");
        assert_eq!(report.files, 2, "{name}");
    }
}

/// The way of the CLI for a TAR plans and writes in one step.
#[test]
fn the_tar_of_the_cli_names_what_changes_and_what_is_gone() {
    let place = TempArchive::new(b"");
    let root = place.directory.join("in");
    fs::create_dir_all(root.join("a")).unwrap();
    fs::write(root.join("a/log"), noise(200_000)).unwrap();
    fs::write(root.join("b"), b"b").unwrap();
    fs::write(root.join("c"), b"c").unwrap();
    let mut writer = OpenOptions::new()
        .append(true)
        .open(root.join("a/log"))
        .unwrap();
    let mut done = false;
    let (report, _) = create_tar_report(
        std::slice::from_ref(&root),
        &place.directory.join("a.tar"),
        &TarWriteOptions {
            variant: TarVariant::Pax,
            compression: None,
        },
        false,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |sample| {
            if sample.bytes_done > 0 && !done {
                done = true;
                writer.write_all(b"more").unwrap();
                fs::remove_file(root.join("b")).unwrap();
            }
        },
    )
    .unwrap();
    assert!(done);
    assert_eq!(report.changed().collect::<Vec<_>>(), ["in/a/log"]);
    assert_eq!(
        left_out(&report),
        BTreeMap::from([("in/b", &InputSkip::Missing)])
    );
    assert_eq!(report.files, 2);
}

#[test]
fn a_single_stream_has_the_file_as_it_was_read() {
    let place = TempArchive::new(b"");
    let log = place.directory.join("app.log");
    let first = noise(300_000);
    let options = CreateOptions {
        format: CreateFormat::stream(StreamFormat::Gzip).unwrap(),
        ..CreateOptions::default()
    };
    fs::write(&log, &first).unwrap();
    let inputs = plan(std::slice::from_ref(&log));
    let mut writer = OpenOptions::new().append(true).open(&log).unwrap();
    let report = create(
        &inputs,
        &place.directory.join("app.log.gz"),
        &options,
        &mut |sample| {
            if sample.phase == CreatePhase::Writing && sample.bytes_done > 0 {
                writer.write_all(b"another line\n").unwrap();
            }
        },
    )
    .unwrap();
    assert_eq!(report.changed().collect::<Vec<_>>(), ["app.log"]);
    assert!(contents(&report)["app.log"].starts_with(&first));
    drop(writer);
    // Without its only file there is no archive.
    fs::remove_file(&log).unwrap();
    let output = place.directory.join("again.gz");
    let refused = create(&inputs, &output, &options, &mut |_| {}).unwrap_err();
    assert!(matches!(refused, ArchiveError::InputUnavailable { .. }));
    assert!(!output.exists());
}

/// An archive with nothing in it would look like a success.
#[test]
fn an_archive_of_which_nothing_is_left_is_refused() {
    let place = TempArchive::new(b"");
    let files = ["one", "two"].map(|name| place.directory.join(name));
    let names = || -> BTreeSet<_> {
        let items = fs::read_dir(&place.directory).unwrap();
        items.map(|item| item.unwrap().file_name()).collect()
    };
    let before = names();
    for (name, options) in formats() {
        for file in &files {
            fs::write(file, b"data").unwrap();
        }
        let inputs = plan(&files);
        for file in &files {
            fs::remove_file(file).unwrap();
        }
        let output = place.directory.join(name);
        let refused = create(&inputs, &output, &options, &mut |_| {});
        assert!(
            matches!(refused, Err(ArchiveError::InputUnavailable { .. })),
            "{name}: {refused:?}"
        );
        assert_eq!(names(), before, "{name}");
    }
}

/// A link that points elsewhere now, and a folder under another name.
#[cfg(unix)]
#[test]
fn links_and_folders_are_taken_as_they_are_found() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let place = TempArchive::new(b"");
    for (name, format) in [
        ("a.zip", CreateFormat::Zip),
        (
            "a.tar",
            CreateFormat::Tar(TarWriteOptions {
                variant: TarVariant::Pax,
                compression: None,
            }),
        ),
    ] {
        let root = place.directory.join(format!("{name} input/in"));
        fs::create_dir_all(root.join("folder")).unwrap();
        fs::write(root.join("folder/file"), b"data").unwrap();
        symlink("folder/file", root.join("link")).unwrap();
        symlink("folder/file", root.join("lost")).unwrap();
        let inputs = plan(std::slice::from_ref(&root));
        fs::remove_file(root.join("link")).unwrap();
        symlink("folder", root.join("link")).unwrap();
        fs::remove_file(root.join("lost")).unwrap();
        fs::set_permissions(root.join("folder"), fs::Permissions::from_mode(0o700)).unwrap();
        let options = CreateOptions {
            format,
            ..CreateOptions::default()
        };
        let output = place.directory.join(name);
        let report = create(&inputs, &output, &options, &mut |_| {}).unwrap();
        let changed: BTreeSet<&str> = report.changed().collect();
        assert_eq!(changed, BTreeSet::from(["in/folder/", "in/link"]), "{name}");
        assert_eq!(
            left_out(&report),
            BTreeMap::from([("in/lost", &InputSkip::Missing)])
        );
        let snapshot = open_archive(
            &output,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        let entry = |name: &str| {
            let mut entries = snapshot.entries.iter();
            entries.find(|entry| entry.name.display == name).unwrap()
        };
        assert_eq!(entry("in/folder/").posix_permissions, Some(0o700), "{name}");
        assert_eq!(report.links, 1, "{name}");
    }
}

/// A file that cannot be read stops the archive, unless problems are skipped.
#[cfg(unix)]
#[test]
fn a_file_that_became_unreadable_is_a_problem_to_skip() {
    use std::os::unix::fs::PermissionsExt;
    let place = TempArchive::new(b"");
    for (name, options) in formats() {
        let root = place.directory.join(format!("{name} input/in"));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("secret"), b"secret").unwrap();
        fs::write(root.join("calm"), b"nothing happens here").unwrap();
        let inputs = plan(std::slice::from_ref(&root));
        fs::set_permissions(root.join("secret"), fs::Permissions::from_mode(0o000)).unwrap();
        if File::open(root.join("secret")).is_ok() {
            return; // The user of the test may read everything.
        }
        let output = place.directory.join(name);
        let refused = create(&inputs, &output, &options, &mut |_| {}).unwrap_err();
        assert!(
            matches!(&refused, ArchiveError::InputUnavailable { reason, .. } if reason.contains("could not be read")),
            "{name}: {refused}"
        );
        assert!(!output.exists(), "{name}");
        let skipping = CreateOptions {
            skip_problems: true,
            ..options
        };
        let report = create(&inputs, &output, &skipping, &mut |_| {})
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(
            matches!(left_out(&report)["in/secret"], InputSkip::Unreadable { .. }),
            "{name}"
        );
        assert_eq!(report.files, 1, "{name}");
    }
}

/// Each input is a stream of its own, and one that is gone does not cost the
/// others.
#[test]
fn a_batch_of_streams_goes_on_without_a_file_that_is_gone() {
    use crate::archive::{BatchOutput, create_archive_batch, plan_create_batch};
    let place = TempArchive::new(b"");
    let sources: Vec<_> = ["a", "b", "c"]
        .map(|name| {
            let path = place.directory.join(name);
            fs::write(&path, name.repeat(1000)).unwrap();
            path
        })
        .into();
    let plan = plan_create_batch(
        &sources,
        BatchOutput::Stream(StreamFormat::Gzip),
        None,
        &InputLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    fs::remove_file(&sources[0]).unwrap();
    append(&sources[2], b"more");
    let output = place.directory.join("out");
    fs::create_dir(&output).unwrap();
    let options = CreateOptions {
        format: CreateFormat::Stream(StreamWriteOptions {
            format: StreamFormat::Gzip,
            level: 1,
        }),
        ..CreateOptions::default()
    };
    let batch = create_archive_batch(
        &plan,
        &output,
        &options,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let gone: Vec<_> = batch.left_out().collect();
    assert_eq!(gone.len(), 1);
    assert_eq!(
        (gone[0].path.as_str(), &gone[0].reason),
        ("a", &InputSkip::Missing)
    );
    assert_eq!(batch.skipped, 1);
    assert_eq!(batch.archives.len(), 2);
    assert!(batch.archives[0].is_complete());
    assert_eq!(batch.archives[1].changed().collect::<Vec<_>>(), ["c"]);
    assert!(!batch.is_complete());
    use crate::archive::post_action::{ArchivedInputs, WrittenArchive};
    let planned =
        ["a.gz", "b.gz", "c.gz"].map(|name| (output.join(name), ArchivedInputs::default()));
    let opened = WrittenArchive::open_batch(
        planned.into(),
        &batch.archives,
        None,
        &CancellationToken::new(),
    );
    assert!(
        opened.is_none(),
        "a missing output would shift every later action"
    );
}

#[test]
fn a_batch_with_only_changed_files_is_incomplete() {
    use crate::archive::{BatchOutput, create_archive_batch, plan_create_batch};
    let place = TempArchive::new(b"");
    let file = place.directory.join("c");
    fs::write(&file, b"before").unwrap();
    let cancel = CancellationToken::new();
    let plan = plan_create_batch(
        std::slice::from_ref(&file),
        BatchOutput::Zip,
        None,
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    append(&file, b"more");
    let batch = create_archive_batch(
        &plan,
        &place.directory,
        &CreateOptions::default(),
        &StreamLimits::user_started(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(batch.archives[0].changed().collect::<Vec<_>>(), ["c"]);
    assert_eq!(batch.skipped, 0);
    assert!(!batch.is_complete());
}

#[test]
fn a_batch_counts_a_missing_file_in_a_written_folder() {
    use crate::archive::{BatchOutput, create_archive_batch, plan_create_batch};
    let place = TempArchive::new(b"");
    let root = place.directory.join("folder");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("a"), b"a").unwrap();
    fs::write(root.join("b"), b"b").unwrap();
    let cancel = CancellationToken::new();
    let plan = plan_create_batch(
        std::slice::from_ref(&root),
        BatchOutput::Zip,
        None,
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    fs::remove_file(root.join("a")).unwrap();
    let batch = create_archive_batch(
        &plan,
        &place.directory,
        &CreateOptions::default(),
        &StreamLimits::user_started(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(batch.archives[0].skipped, 1);
    assert_eq!(batch.skipped, 1);
    assert!(!batch.is_complete());
}

#[test]
fn nested_creations_with_one_plan_keep_separate_reports() {
    let place = TempArchive::new(b"");
    let file = place.directory.join("log");
    fs::write(&file, b"before").unwrap();
    let inputs = plan(std::slice::from_ref(&file));
    append(&file, b"more");
    let options = CreateOptions::default();
    let mut second = None;
    let first = create(
        &inputs,
        &place.directory.join("one.zip"),
        &options,
        &mut |sample| {
            if sample.phase == CreatePhase::Verifying && second.is_none() {
                second = Some(
                    create(
                        &inputs,
                        &place.directory.join("two.zip"),
                        &options,
                        &mut |_| {},
                    )
                    .unwrap(),
                );
            }
        },
    )
    .unwrap();
    for report in [second.expect("another write during verification"), first] {
        assert_eq!(report.changed().collect::<Vec<_>>(), ["log"]);
    }
}

/// A save is strict. When the user skips problems, it is done again with what
/// is there then, and an entry stays if its new version cannot be read.
#[test]
fn a_save_is_done_again_without_the_files_that_are_gone() {
    use crate::archive::{ChangedInputs, InputRequest, StagedFiles, UpdateMode, plan_inputs};
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"kept", b"old one"),
            EntryFixture::stored(b"log", b"old log"),
        ],
        b"",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let sources: Vec<_> = ["kept", "log", "new"]
        .map(|name| {
            let path = archive.directory.join("in").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, format!("new {name}")).unwrap();
            path
        })
        .into();
    let cancel = CancellationToken::new();
    let snapshot = open_archive(
        &archive.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &cancel,
    )
    .unwrap();
    let (nothing, no_files) = (BTreeSet::new(), StagedFiles::default());
    let mut plan = plan_inputs(
        &snapshot,
        super::add_files::no_edits(&nothing, &no_files),
        &InputRequest {
            sources: &sources,
            destination: "",
            mode: UpdateMode::AddReplace,
            filter: None,
        },
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    fs::remove_file(&sources[0]).unwrap();
    append(&sources[1], b" and more");
    let output = archive.directory.join("saved.zip");
    let mut changes = ChangedInputs::default();
    let mut attempts = 0;
    let saved = loop {
        attempts += 1;
        let (mut removed, mut files, mut folders) = (
            BTreeSet::new(),
            StagedFiles::default(),
            NewFolders::default(),
        );
        plan.stage(&mut removed, &mut files, &mut folders);
        let edits = ArchiveEdits {
            new_folders: &folders,
            ..super::add_files::no_edits(&removed, &files)
        };
        let result = save_archive_with_progress(
            &snapshot,
            edits,
            SaveTarget::NewFile(&output),
            &StreamLimits::user_started(),
            &cancel,
            &WorkProgressSink::default(),
        );
        match result {
            Ok(saved) => break saved,
            Err(error) => {
                assert!(!output.exists(), "a save that stops writes nothing");
                plan = plan
                    .after_change(&error, &mut changes, &cancel)
                    .unwrap()
                    .unwrap_or_else(|| panic!("{error}"));
            }
        }
    };
    assert!(attempts > 1);
    let gone: Vec<_> = plan.left_out().collect();
    assert_eq!(gone.len(), 1);
    assert_eq!(
        (gone[0].path.as_str(), &gone[0].reason),
        ("kept", &InputSkip::Missing)
    );
    assert_eq!(changes.paths().collect::<Vec<_>>(), ["log"]);
    let read = |name: &str| {
        let entries = &saved.snapshot.entries;
        let id = entries
            .iter()
            .find(|entry| entry.name.display == name)
            .unwrap()
            .id;
        let out = archive.directory.join(format!("read-{name}"));
        extract_archive(
            &saved.snapshot,
            &ExtractionSelection::ExactEntries(vec![id]),
            &out,
            &ExtractionLimits::default(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        fs::read_to_string(out.join(name)).unwrap()
    };
    assert_eq!(read("kept"), "old one");
    assert_eq!(read("log"), "new log and more");
    assert_eq!(read("new"), "new new");
}
