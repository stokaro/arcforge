//! What a writer leaves beside the file it wrote: nothing. The private
//! folder of a save goes only when it is empty, and on NFS and FUSE a file
//! that is removed while it is open stays in its folder under a hidden
//! name. So every handle to the staged file has to be closed first, after a
//! save, a failure and Cancel (#1063).
//!
//! On Linux `folder::remove_staged` treats every volume as macOS treats NFS,
//! where any open handle keeps the file, and `folder::remove_stage` fails the
//! test when a folder stays. `fat_volume_publication` in `no_hard_links`
//! runs the same operations on a real volume.

use super::super::rar::{RarRecoveryVolumes, rebuild_rar_volume_set};
use super::super::stream::{StreamFormat, StreamWriteOptions};
use super::super::tar::{TarVariant, TarWriteOptions};
use super::super::wim::{WimCompression, WimWriteOptions};
use super::super::work_progress::WorkPhase;
use super::no_hard_links::{create, holds_only, inputs, plan, rar, tests_clean};
use super::*;

/// A new archive in each format that ArcForge writes.
fn formats() -> Vec<(&'static str, CreateFormat)> {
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
    let mut set = rar(Some(32 * 1024));
    if let CreateFormat::Rar(options) = &mut set {
        options.recovery_volumes = Some(RarRecoveryVolumes::Count(1));
    }
    vec![
        ("one.zip", CreateFormat::Zip),
        (
            "one.7z",
            CreateFormat::SevenZip(crate::archive::sevenz::SevenZipWriteOptions::level(1)),
        ),
        ("one.tar", tar(None)),
        ("one.tar.gz", tar(Some(gzip))),
        ("one.cab", CreateFormat::Cab),
        (
            "one.wim",
            CreateFormat::Wim(WimWriteOptions {
                compression: WimCompression::Xpress,
            }),
        ),
        ("one.rar", rar(None)),
        ("set.rar", set),
    ]
}

/// The files in `folder` by name, without the private folder of a save.
fn names(folder: &Path) -> Vec<String> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect()
}

fn unchanged(folder: &Path, before: &[String], case: &str) {
    let before: Vec<&str> = before.iter().map(String::as_str).collect();
    holds_only(folder, &before, case);
}

/// Create `path`, then once more into `other` with Cancel in each phase and
/// with the name taken before the archive gets it.
fn created(
    inputs: &NewArchiveInputs,
    out: &Path,
    name: &str,
    format: CreateFormat,
    case: &str,
) -> CreatedArchive {
    for phase in [
        CreatePhase::Writing,
        CreatePhase::Verifying,
        CreatePhase::RecoveryVolumes,
        CreatePhase::Publishing,
    ] {
        let before = names(out);
        let case = format!("{case} {name}, Cancel while {phase:?}");
        let cancel = CancellationToken::new();
        let mut reached = false;
        let result = create_archive(
            inputs,
            &out.join(name),
            &CreateOptions {
                format,
                ..CreateOptions::default()
            },
            &StreamLimits::default(),
            &cancel,
            &mut |at| {
                if at.phase == phase {
                    reached = true;
                    cancel.cancel();
                }
            },
        );
        if reached {
            assert!(
                matches!(result, Err(ArchiveError::Cancelled)),
                "{case}: {result:?}"
            );
            unchanged(out, &before, &case);
        } else {
            assert_eq!(phase, CreatePhase::RecoveryVolumes, "{case}");
            for file in published(&result.unwrap(), &out.join(name)) {
                fs::remove_file(file).unwrap();
            }
        }
    }

    let before = names(out);
    let archive = create(inputs, &out.join(name), format)
        .unwrap_or_else(|error| panic!("{case} {name}: {error}"));
    let files = published(&archive, &out.join(name));
    tests_clean(&archive.snapshot, &format!("{case} {name}"));
    let mut expected = before.clone();
    expected.extend(
        files
            .iter()
            .map(|file| file.file_name().unwrap().to_string_lossy().into_owned()),
    );
    unchanged(out, &expected, &format!("{case} {name}"));

    // Another program takes the name just before the archive gets it.
    drop(archive);
    for file in &files {
        fs::remove_file(file).unwrap();
    }
    let result = create_archive(
        inputs,
        &out.join(name),
        &CreateOptions {
            format,
            ..CreateOptions::default()
        },
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |at| {
            if at.phase == CreatePhase::Publishing {
                fs::write(files.last().unwrap(), b"someone else's file").unwrap();
            }
        },
    );
    assert!(
        matches!(result, Err(ArchiveError::DestinationExists(_))),
        "{case} {name}: {result:?}"
    );
    fs::remove_file(files.last().unwrap()).unwrap();
    unchanged(out, &before, &format!("{case} {name}, the name is taken"));
    create(inputs, &out.join(name), format).unwrap()
}

/// The files that a new archive consists of.
fn published(archive: &CreatedArchive, destination: &Path) -> Vec<PathBuf> {
    let report = &archive.report;
    if report.volumes.is_empty() {
        return vec![destination.to_path_buf()];
    }
    report
        .volumes
        .iter()
        .chain(&report.recovery_volumes)
        .map(PathBuf::from)
        .collect()
}

/// A sink that cancels at the first report of `phase`.
fn canceling(phase: WorkPhase, cancel: &CancellationToken) -> WorkProgressSink {
    let cancel = cancel.clone();
    WorkProgressSink::new(move |at| {
        if at.phase == phase {
            cancel.cancel();
        }
    })
}

/// Save a copy of `snapshot` without its largest file, and then save over
/// the copy, each also with Cancel.
fn saved(snapshot: &ArchiveSnapshot, copy: &Path, case: &str) {
    let folder = copy.parent().unwrap();
    let removed = |snapshot: &ArchiveSnapshot| {
        let file = snapshot
            .entries
            .iter()
            .filter(|entry| entry.kind == EntryKind::File)
            .max_by_key(|entry| entry.size)
            .unwrap();
        BTreeSet::from([file.id])
    };
    let save = |snapshot: &ArchiveSnapshot,
                target: SaveTarget<'_>,
                cancel: &CancellationToken,
                progress: &WorkProgressSink| {
        save_archive_with_progress(
            snapshot,
            ArchiveEdits {
                removed: &removed(snapshot),
                renamed: &Renames::new(),
                utf8: &Utf8Conversions::new(),
                archive_comment: None,
                new_folders: &NewFolders::new(),
                files: &StagedFiles::default(),
            },
            target,
            &StreamLimits::default(),
            cancel,
            progress,
        )
    };
    let before = names(folder);
    for phase in [WorkPhase::Writing, WorkPhase::CheckingWritten] {
        let cancel = CancellationToken::new();
        let result = save(
            snapshot,
            SaveTarget::NewFile(copy),
            &cancel,
            &canceling(phase, &cancel),
        );
        if cancel.is_cancelled() {
            assert!(
                matches!(result, Err(ArchiveError::Cancelled)),
                "{case} {phase:?}: {result:?}"
            );
        } else {
            result.unwrap_or_else(|error| panic!("{case} {phase:?}: {error}"));
            fs::remove_file(copy).unwrap();
        }
        unchanged(folder, &before, &format!("{case}, Cancel while {phase:?}"));
    }
    let silent = WorkProgressSink::default();
    let running = CancellationToken::new();
    let first = save(snapshot, SaveTarget::NewFile(copy), &running, &silent)
        .unwrap_or_else(|error| panic!("{case}: {error}"));
    assert_eq!(first.report.post_commit_warnings, [""; 0], "{case}");
    tests_clean(&first.snapshot, case);
    let mut expected = before;
    expected.push(copy.file_name().unwrap().to_string_lossy().into_owned());
    unchanged(folder, &expected, case);

    // Save another one over itself, as the desktop does: with a review of
    // the finished file, first declined and then approved.
    fs::copy(snapshot.path(), copy.with_extension("again")).unwrap();
    expected.push(
        copy.with_extension("again")
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
    );
    let again = opened(&copy.with_extension("again"));
    let reviewed = |review: &ReviewRewrite<'_>| {
        save_archive_reviewed(
            &again,
            ArchiveEdits {
                removed: &removed(&again),
                renamed: &Renames::new(),
                utf8: &Utf8Conversions::new(),
                archive_comment: None,
                new_folders: &NewFolders::new(),
                files: &StagedFiles::default(),
            },
            SaveTarget::ReplaceSource,
            &StreamLimits::default(),
            &running,
            review,
        )
    };
    let declined = reviewed(&|_| Err(ArchiveError::Cancelled));
    assert!(
        matches!(declined, Err(ArchiveError::Cancelled)),
        "{case}: {declined:?}"
    );
    unchanged(folder, &expected, &format!("{case}, declined"));
    let second = reviewed(&|preview| preview.approve(preview.review_id.as_deref().unwrap()))
        .unwrap_or_else(|error| panic!("{case}, over the file: {error}"));
    assert_eq!(second.report.post_commit_warnings, [""; 0], "{case}");
    tests_clean(&second.snapshot, case);
    drop((again, second));
    fs::remove_file(copy.with_extension("again")).unwrap();
    expected.pop();
    unchanged(folder, &expected, &format!("{case}, over the file"));
}

fn opened(path: &Path) -> ArchiveSnapshot {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

/// Everything that writes an archive or a file in place of one.
pub(super) fn every_writer(root: &Path, case: &str) {
    let input = inputs(root);
    let out = root.join("archives");
    fs::create_dir(&out).unwrap();
    let all = plan(std::slice::from_ref(&input));
    for (name, format) in formats() {
        let archive = created(&all, &out, name, format, case);
        if archive.report.volumes.is_empty() && name != "one.cab" {
            let copy = out.join(format!("copy of {name}"));
            saved(&archive.snapshot, &copy, &format!("{case} copy of {name}"));
        }
    }
    let one = plan(&[input.join("noise.bin")]);
    for format in StreamFormat::ALL {
        if let Some(written) = CreateFormat::stream(format) {
            created(
                &one,
                &out,
                &format!("noise.{}", format.extension()),
                written,
                case,
            );
        }
    }

    // An Electron archive, which ArcForge changes and does not create.
    let asar = root.join("one.asar");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/asar/app.asar");
    fs::copy(fixture, &asar).unwrap();
    saved(
        &opened(&asar),
        &out.join("copy of one.asar"),
        &format!("{case} copy of one.asar"),
    );

    converted(&opened(&out.join("one.7z")), &out, case);
    split_and_joined(&input.join("noise.bin"), &out, case);
    rebuilt(&out, case);
}

fn converted(source: &ArchiveSnapshot, out: &Path, case: &str) {
    for format in [
        ConversionFormat::Zip,
        ConversionFormat::SevenZip,
        ConversionFormat::Tar,
    ] {
        let case = format!("{case}, converted to {format:?}");
        let output = out.join(format!("converted.{format:?}"));
        let convert = |cancel: &CancellationToken, stop: bool| {
            convert_archive(
                source,
                &output,
                ConversionOptions {
                    format,
                    consent: ConversionConsent::default(),
                },
                &ExtractionLimits::default(),
                cancel,
                &mut |at| {
                    if stop && matches!(at, ConversionProgress::Publishing) {
                        cancel.cancel();
                    }
                },
            )
        };
        let mut before = names(out);
        let canceled = convert(&CancellationToken::new(), true);
        assert!(
            matches!(canceled, Err(ArchiveError::Cancelled)),
            "{case}: {canceled:?}"
        );
        unchanged(out, &before, &case);
        let written = convert(&CancellationToken::new(), false)
            .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(written.written.post_commit_warnings, [""; 0], "{case}");
        before.push(output.file_name().unwrap().to_string_lossy().into_owned());
        unchanged(out, &before, &case);
        tests_clean(&opened(&output), &case);
    }
}

fn split_and_joined(input: &Path, out: &Path, case: &str) {
    let mut before = names(out);
    let parts = out.join("parts.bin");
    for phase in [WorkPhase::Writing, WorkPhase::CheckingWritten] {
        let cancel = CancellationToken::new();
        let stopped = split_file(input, &parts, 30_000, &cancel, &canceling(phase, &cancel));
        assert!(
            matches!(stopped, Err(ArchiveError::Cancelled)),
            "{case} split {phase:?}: {stopped:?}"
        );
        unchanged(out, &before, &format!("{case} split {phase:?}"));
    }
    let silent = WorkProgressSink::default();
    let split = split_file(input, &parts, 30_000, &CancellationToken::new(), &silent)
        .unwrap_or_else(|error| panic!("{case} split: {error}"));
    before.extend((1..=3).map(|index| format!("parts.bin.{index:03}")));
    unchanged(out, &before, &format!("{case} split"));

    let first = Path::new(&split.written[0]);
    let joined = out.join("whole.bin");
    for phase in [WorkPhase::Writing, WorkPhase::CheckingWritten] {
        let cancel = CancellationToken::new();
        let stopped = join_parts(first, &joined, None, &cancel, &canceling(phase, &cancel));
        assert!(
            matches!(stopped, Err(ArchiveError::Cancelled)),
            "{case} join {phase:?}: {stopped:?}"
        );
        unchanged(out, &before, &format!("{case} join {phase:?}"));
    }
    join_parts(first, &joined, None, &CancellationToken::new(), &silent)
        .unwrap_or_else(|error| panic!("{case} join: {error}"));
    before.push("whole.bin".into());
    unchanged(out, &before, &format!("{case} join"));
    assert_eq!(
        fs::read(&joined).unwrap(),
        fs::read(input).unwrap(),
        "{case}"
    );
}

/// Rebuild a missing volume of the RAR set from its recovery volume.
fn rebuilt(out: &Path, case: &str) {
    let volumes: Vec<String> = names(out)
        .into_iter()
        .filter(|name| name.starts_with("set.") && name.ends_with(".rar"))
        .collect();
    assert!(volumes.len() > 1, "{case}: {volumes:?}");
    let missing = volumes.iter().find(|name| name.ends_with("2.rar")).unwrap();
    let whole = fs::read(out.join(missing)).unwrap();
    fs::remove_file(out.join(missing)).unwrap();
    let other = volumes.iter().find(|name| *name != missing).unwrap();
    let mut before = names(out);
    let report = rebuild_rar_volume_set(
        &out.join(other),
        out,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap_or_else(|error| panic!("{case} rebuild: {error}"));
    assert_eq!(report.written, [out.join(missing)], "{case}");
    assert!(
        fs::read(out.join(missing)).unwrap() == whole,
        "{case}: the rebuilt volume differs"
    );
    before.push(missing.clone());
    unchanged(out, &before, &format!("{case} rebuild"));
}

#[test]
fn no_writer_leaves_its_private_folder() {
    let file = TempArchive::new(b"");
    every_writer(&file.directory, "a new folder");
}

/// While the document has let go of its file, another program can give the
/// name to another file. The document must not go on with that one.
#[cfg(target_os = "linux")]
#[test]
fn a_file_that_takes_the_name_meanwhile_is_not_read() {
    let file = TempArchive::new(b"");
    let all = plan(&[inputs(&file.directory)]);
    let out = file.directory.join("archives");
    fs::create_dir(&out).unwrap();
    for (name, format) in formats() {
        if name == "set.rar" {
            continue;
        }
        let output = out.join(name);
        super::super::provider::WHILE_CLOSED.set(Some(|path| {
            let other = path.with_extension("other");
            fs::copy(path, &other).unwrap();
            fs::rename(other, path).unwrap();
        }));
        let archive =
            create(&all, &output, format).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(
            super::super::provider::WHILE_CLOSED.take().is_none(),
            "{name}: the document let go of its file"
        );
        let warnings = &archive.report.post_commit_warnings;
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("could not be reopened")),
            "{name}: {warnings:?}"
        );
        let read = test_archive(
            &archive.snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        );
        assert!(
            read.as_ref().map_or(true, |report| report.verified == 0),
            "{name}: {read:?}"
        );
        fs::remove_file(output).unwrap();
        unchanged(&out, &[], name);
    }
}
