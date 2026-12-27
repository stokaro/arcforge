//! Extracted files and new archives get the permissions that other programs
//! give them (#1159): those of the archive, less the umask, and those of any
//! new file.

use std::collections::BTreeMap;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::time::{Duration, UNIX_EPOCH};

use super::super::rar::RarWriteOptions;
use super::super::sevenz::SevenZipWriteOptions;
use super::super::source::{OpenRequest, TraversalBudget, TraversalLimits};
use super::super::tar::{TarVariant, TarWriteOptions};
use super::super::wim::WimWriteOptions;
use super::no_hard_links::plan;
use super::*;
use crate::archive::{
    ConflictChoice, CreateReport, OutputAccess, StreamedExtraction, VolumeKind, VolumeOptions,
    create_archive_files, extract_archive_streaming,
};

const TIME: u64 = 1_000_000_000;

fn mode_of(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
}

/// What the umask of the test leaves of `mode`.
pub(super) fn usual(mode: u32) -> u32 {
    let place = TempArchive::new(b"");
    let probe = place.directory.join("probe");
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&probe)
        .unwrap();
    mode_of(&probe)
}

/// The items of the tree with the modes they have on disk. A folder comes
/// after its contents.
const ITEMS: [(&str, u32); 9] = [
    ("in/bin/run.sh", 0o755),
    ("in/bin/setuid", 0o4755),
    ("in/bin", 0o755),
    ("in/locked/file", 0o444),
    ("in/locked", 0o555),
    ("in/secret", 0o600),
    ("in/shared", 0o666),
    ("in/plain", 0o640),
    ("in", 0o755),
];

fn tree(place: &Path) -> PathBuf {
    for folder in ["in/bin", "in/locked"] {
        fs::create_dir_all(place.join(folder)).unwrap();
    }
    // Links are made last and must not give their folder a new time.
    std::os::unix::fs::symlink("run.sh", place.join("in/bin/link")).unwrap();
    for (name, mode) in ITEMS {
        let path = place.join(name);
        if !path.is_dir() {
            fs::write(&path, name).unwrap();
        }
        let file = File::open(&path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(TIME))
            .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    }
    place.join("in")
}

/// Give the owner access again, so that the folder can be removed.
fn unlock(root: &Path) {
    for folder in ["in/locked", "in"] {
        let path = root.join(folder);
        if path.is_dir() {
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}

fn create(
    inputs: &NewArchiveInputs,
    path: &Path,
    options: &CreateOptions,
) -> Result<CreateReport, ArchiveError> {
    create_archive_files(
        inputs,
        path,
        options,
        None,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .map(|created| created.report)
}

fn formats() -> [(&'static str, CreateFormat); 5] {
    let tar = |variant| {
        CreateFormat::Tar(TarWriteOptions {
            variant,
            compression: None,
        })
    };
    [
        ("a.zip", CreateFormat::Zip),
        ("a.tar", tar(TarVariant::Pax)),
        ("gnu.tar", tar(TarVariant::Gnu)),
        (
            "a.7z",
            CreateFormat::SevenZip(SevenZipWriteOptions::level(1)),
        ),
        ("a.rar", CreateFormat::Rar(RarWriteOptions::default())),
    ]
}

fn extract(
    archive: &Path,
    output: &Path,
    options: &ExtractionOptions,
) -> Result<ExtractionReport, ArchiveError> {
    let snapshot = open_archive(
        archive,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )?;
    extract_archive_with(
        &snapshot,
        &ExtractionSelection::All,
        output,
        options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

/// Extract a TAR while it is read, as `afc extract` does.
fn stream(archive: &Path, output: &Path, options: &ExtractionOptions) -> ExtractionReport {
    let cancel = CancellationToken::new();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let streamed = extract_archive_streaming(
        archive,
        &OpenRequest::new(&policy, &limits, &budget),
        output,
        options,
        &ExtractionLimits::default(),
        &cancel,
        &mut |_| {},
    );
    let StreamedExtraction::Extracted(streamed) = streamed.unwrap() else {
        panic!("not streamed")
    };
    streamed.report
}

fn modes(root: &Path) -> BTreeMap<&'static str, u32> {
    ITEMS
        .iter()
        .map(|&(name, _)| (name, mode_of(&root.join(name))))
        .collect()
}

#[test]
fn an_extraction_gives_the_permissions_and_times_of_the_archive() {
    let place = TempArchive::new(b"");
    let root = tree(&place.directory);
    let inputs = plan(std::slice::from_ref(&root));
    let expected: BTreeMap<_, _> = ITEMS
        .iter()
        .map(|&(name, mode)| (name, usual(mode & 0o777)))
        .collect();
    let exact: BTreeMap<_, _> = ITEMS
        .iter()
        .map(|&(name, mode)| (name, mode & 0o777))
        .collect();
    let private: BTreeMap<_, _> = ITEMS
        .iter()
        .map(|&(name, _)| {
            let folder = root.with_file_name("").join(name).is_dir();
            (name, if folder { 0o700 } else { 0o600 })
        })
        .collect();
    let options = |access, preserve_metadata| ExtractionOptions {
        access,
        preserve_metadata,
        ..ExtractionOptions::default()
    };
    for (name, format) in formats() {
        let archive = place.directory.join(name);
        let format = CreateOptions {
            format,
            ..CreateOptions::default()
        };
        create(&inputs, &archive, &format).unwrap();
        for streamed in [false, true] {
            if streamed && !name.ends_with(".tar") {
                continue;
            }
            for (case, options, modes_wanted) in [
                ("usual", options(OutputAccess::Usual, false), &expected),
                ("exact", options(OutputAccess::Usual, true), &exact),
                ("private", options(OutputAccess::Private, false), &private),
            ] {
                let case = format!("{name} {case} streamed {streamed}");
                let output = place.directory.join(case.replace(' ', "-"));
                let report = if streamed {
                    stream(&archive, &output, &options)
                } else {
                    extract(&archive, &output, &options).unwrap()
                };
                assert_eq!(report.status, ExtractionStatus::Completed, "{case}");
                assert!(report.warnings.is_empty(), "{case}: {:?}", report.warnings);
                assert_eq!(&modes(&output), modes_wanted, "{case}");
                let own = if options.access == OutputAccess::Private {
                    0o700
                } else {
                    usual(0o777)
                };
                assert_eq!(mode_of(&output), own, "{case}");
                for (item, _) in ITEMS {
                    let time = fs::metadata(output.join(item)).unwrap().modified().unwrap();
                    let time = time.duration_since(UNIX_EPOCH).unwrap().as_secs();
                    assert_eq!(time, TIME, "{case}: {item}");
                }
                unlock(&output);
            }
        }
    }
    unlock(&place.directory);
}

/// The archive says nothing of permissions, or a folder has no entry.
#[test]
fn what_the_archive_does_not_describe_is_as_any_new_file() {
    let place = TempArchive::new(b"");
    let root = place.directory.join("in");
    fs::create_dir_all(root.join("folder")).unwrap();
    fs::write(root.join("folder/run.sh"), b"#!/bin/sh\n").unwrap();
    fs::set_permissions(
        root.join("folder/run.sh"),
        fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    for (name, format) in [
        ("a.wim", CreateFormat::Wim(WimWriteOptions::default())),
        ("a.cab", CreateFormat::Cab),
    ] {
        let archive = place.directory.join(name);
        let options = CreateOptions {
            format,
            ..CreateOptions::default()
        };
        create(&plan(std::slice::from_ref(&root)), &archive, &options).unwrap();
        for preserve_metadata in [false, true] {
            let output = place.directory.join(format!("{name}-{preserve_metadata}"));
            let options = ExtractionOptions {
                preserve_metadata,
                ..ExtractionOptions::default()
            };
            extract(&archive, &output, &options).unwrap();
            assert_eq!(mode_of(&output.join("in")), usual(0o777), "{name}");
            assert_eq!(mode_of(&output.join("in/folder")), usual(0o777), "{name}");
            assert_eq!(
                mode_of(&output.join("in/folder/run.sh")),
                usual(0o666),
                "{name}"
            );
        }
    }
    // Only the file has an entry.
    let fixture = zip_fixture(&[EntryFixture::stored(b"a/b/file", b"data")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let output = archive.directory.join("out");
    extract(&archive.path, &output, &ExtractionOptions::default()).unwrap();
    assert_eq!(mode_of(&output.join("a")), usual(0o777));
    assert_eq!(mode_of(&output.join("a/b")), usual(0o777));
}

/// A file that takes the place of another one, or a name beside it, is made
/// in another way than a new one.
#[test]
fn files_in_an_existing_folder_get_the_same_permissions() {
    let place = TempArchive::new(b"");
    let root = tree(&place.directory);
    let archive = place.directory.join("a.zip");
    let inputs = plan(std::slice::from_ref(&root));
    create(&inputs, &archive, &CreateOptions::default()).unwrap();
    for (case, files, whole_files, name) in [
        ("replace", ConflictChoice::Replace, false, "run.sh"),
        ("both", ConflictChoice::KeepBoth, false, "run (2).sh"),
        ("whole", ConflictChoice::Replace, true, "run.sh"),
    ] {
        let output = place.directory.join(case);
        fs::create_dir_all(output.join("in/bin")).unwrap();
        fs::write(output.join("in/bin/run.sh"), b"older").unwrap();
        fs::set_permissions(
            output.join("in/bin/run.sh"),
            fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        fs::set_permissions(output.join("in/bin"), fs::Permissions::from_mode(0o711)).unwrap();
        let options = ExtractionOptions {
            placement: Placement::ExistingDirectory,
            files,
            folders: ConflictChoice::Merge,
            whole_files,
            ..ExtractionOptions::default()
        };
        let report = extract(&archive, &output, &options).unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed, "{case}");
        let name = if cfg!(target_os = "macos") {
            name.replace("run (2)", "run 2")
        } else {
            name.to_owned()
        };
        let written = output.join("in/bin").join(name);
        assert_eq!(mode_of(&written), usual(0o755), "{case}");
        assert_eq!(mode_of(&output.join("in/secret")), usual(0o600), "{case}");
        // The folder that was there keeps what it had.
        assert_eq!(mode_of(&output.join("in/bin")), 0o711, "{case}");
        unlock(&output);
    }
    unlock(&place.directory);
}

/// No file is open to others while it is written if it is not afterwards.
#[test]
fn a_secret_file_is_never_open_to_others() {
    let place = TempArchive::new(b"");
    let root = place.directory.join("in");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("secret"), vec![7_u8; 400_000]).unwrap();
    fs::set_permissions(root.join("secret"), fs::Permissions::from_mode(0o600)).unwrap();
    let inputs = plan(std::slice::from_ref(&root));
    for (name, format) in formats() {
        let archive = place.directory.join(name);
        let options = CreateOptions {
            format,
            ..CreateOptions::default()
        };
        create(&inputs, &archive, &options).unwrap();
        let snapshot = open_archive(
            &archive,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        let output = place.directory.join(format!("{name}-out"));
        let mut seen = 0;
        extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {
                if let Ok(metadata) = fs::metadata(output.join("in/secret")) {
                    seen += 1;
                    assert_eq!(metadata.permissions().mode() & 0o077, 0, "{name}");
                }
            },
        )
        .unwrap();
        assert!(seen > 0, "{name}");
    }
}

#[test]
fn a_new_archive_is_as_any_new_file() {
    let place = TempArchive::new(b"");
    let root = place.directory.join("in");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("file"), b"data").unwrap();
    let inputs = plan(std::slice::from_ref(&root));
    let new = usual(0o666);
    for (name, format) in formats() {
        let archive = place.directory.join(name);
        let options = CreateOptions {
            format,
            ..CreateOptions::default()
        };
        create(&inputs, &archive, &options).unwrap();
        assert_eq!(mode_of(&archive), new, "{name}");
    }
    let parts = CreateOptions {
        volumes: Some(VolumeOptions {
            size: crate::archive::MIN_VOLUME_SIZE,
            kind: VolumeKind::Numbered,
        }),
        ..CreateOptions::default()
    };
    fs::write(root.join("more"), vec![1; 10]).unwrap();
    let report = create(&inputs, &place.directory.join("parts.zip"), &parts).unwrap();
    for volume in &report.volumes {
        assert_eq!(mode_of(volume), new);
    }
    // Save As makes a new file, and Save in place keeps what the file has.
    let archive = place.directory.join("a.zip");
    fs::set_permissions(&archive, fs::Permissions::from_mode(0o604)).unwrap();
    let snapshot = open_archive(
        &archive,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let removed = BTreeSet::from([1]);
    let files = StagedFiles::default();
    let edits = super::add_files::no_edits(&removed, &files);
    let copy = place.directory.join("copy.zip");
    for (target, path, mode) in [
        (SaveTarget::NewFile(&copy), &copy, new),
        (SaveTarget::ReplaceSource, &archive, 0o604),
    ] {
        save_archive_with_progress(
            &snapshot,
            edits,
            target,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap();
        assert_eq!(mode_of(path), mode);
    }
}
